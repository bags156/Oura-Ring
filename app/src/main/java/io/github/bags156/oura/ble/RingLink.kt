package io.github.bags156.oura.ble

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.content.Context
import android.os.Build
import io.github.bags156.oura.ring.RingLog
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeout

/**
 * One GATT connection to an Oura ring: the Android counterpart of open_oura's
 * `oura-link::ble` and open_health's iOS `BLETransport`.
 *
 * It only moves bytes. Requests from the Rust core go out on `…0002` as
 * write-with-response, one at a time; every notification from `…0003`–`…0006` is fed
 * back via [onFrame]. Ring 5 history arrives as thousands of tiny notifications, so
 * history payload packets are coalesced (up to 32 KB) before crossing into Rust;
 * command replies and batch summaries flush the buffer and go through immediately,
 * which keeps the byte order intact (Rust's parser walks concatenated packets).
 */
@SuppressLint("MissingPermission")
class RingLink private constructor(
    private val context: Context,
    val device: BluetoothDevice,
) {
    private var gatt: BluetoothGatt? = null
    private val opMutex = Mutex()
    @Volatile private var pending: CompletableDeferred<Int>? = null
    private val connected = CompletableDeferred<Unit>()
    private var writeChar: BluetoothGattCharacteristic? = null
    private val writes = Channel<ByteArray>(Channel.UNLIMITED)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    @Volatile private var closed = false
    @Volatile var stage: String = "starting"
        private set
    @Volatile var mtu: Int = 23
        private set

    /** Receives every inbound frame (possibly several packets concatenated). */
    @Volatile var onFrame: ((ByteArray) -> Unit)? = null

    /** Called once when the link drops or is closed. */
    @Volatile var onDisconnect: ((String) -> Unit)? = null

    val isOpen: Boolean get() = !closed

    private val history = ByteArrayOutputStream()
    private var historyFrames = 0

    private val callback = object : BluetoothGattCallback() {
        override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                RingLog.d("ble", "GATT connected")
                connected.complete(Unit)
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                RingLog.d("ble", "GATT disconnected (status $status) during '$stage'")
                val err = IOException("ring disconnected (status $status)")
                connected.completeExceptionally(err)
                pending?.completeExceptionally(err)
                shutdown("disconnected (status $status)")
            }
        }

        override fun onMtuChanged(g: BluetoothGatt, mtu: Int, status: Int) {
            this@RingLink.mtu = mtu
            pending?.complete(status)
        }

        override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
            pending?.complete(status)
        }

        override fun onDescriptorWrite(g: BluetoothGatt, d: BluetoothGattDescriptor, status: Int) {
            pending?.complete(status)
        }

        override fun onCharacteristicWrite(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) {
            pending?.complete(status)
        }

        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic, value: ByteArray) {
            receive(value)
        }

        @Deprecated("Android 12 and older")
        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic) {
            if (Build.VERSION.SDK_INT < 33) {
                @Suppress("DEPRECATION")
                c.value?.let { receive(it.copyOf()) }
            }
        }
    }

    private suspend fun open() {
        stage = "connecting"
        val g = device.connectGatt(context, false, callback, BluetoothDevice.TRANSPORT_LE)
            ?: throw IOException("Android refused to open a Bluetooth connection")
        gatt = g
        connected.await()
        // let a bonded link finish encrypting before the first GATT request
        delay(if (device.bondState == BluetoothDevice.BOND_BONDED) 600 else 250)

        stage = "negotiating MTU"
        runCatching { gattOp(8_000) { g.requestMtu(247) } }
            .onFailure { RingLog.d("ble", "MTU request failed: ${it.message}") }
        RingLog.d("ble", "MTU $mtu")

        stage = "discovering services"
        val st = gattOp(15_000) { g.discoverServices() }
        if (st != BluetoothGatt.GATT_SUCCESS) throw IOException("service discovery failed (status $st)")
        val svc = g.getService(SERVICE) ?: throw IOException("this device has no Oura ring service — wrong device?")
        writeChar = svc.getCharacteristic(WRITE) ?: throw IOException("ring write characteristic missing")

        stage = "subscribing"
        var subscribed = 0
        for (c in svc.characteristics) {
            if (c.uuid !in NOTIFY) continue
            val notify = c.properties and BluetoothGattCharacteristic.PROPERTY_NOTIFY != 0
            val indicate = c.properties and BluetoothGattCharacteristic.PROPERTY_INDICATE != 0
            if (!notify && !indicate) continue
            g.setCharacteristicNotification(c, true)
            val d = c.getDescriptor(CCCD) ?: continue
            val value = if (notify) BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE else BluetoothGattDescriptor.ENABLE_INDICATION_VALUE
            val ws = gattOp(10_000) { writeDescriptor(g, d, value) }
            if (ws != BluetoothGatt.GATT_SUCCESS) {
                throw IOException(
                    "couldn't subscribe to ring notifications (status $ws). " +
                        "If this keeps happening, remove the ring from Android's Bluetooth settings and pair again.",
                )
            }
            subscribed++
        }
        if (subscribed == 0) throw IOException("ring has no notification characteristics")
        RingLog.d("ble", "subscribed to $subscribed characteristics")
        g.requestConnectionPriority(BluetoothGatt.CONNECTION_PRIORITY_HIGH)

        stage = "ready"
        scope.launch { writerLoop() }
    }

    /** Queue one request frame (called from the Rust core's thread). */
    fun send(data: ByteArray) {
        if (!closed) writes.trySend(data)
    }

    private suspend fun writerLoop() {
        for (data in writes) {
            val g = gatt ?: break
            val c = writeChar ?: break
            try {
                var attempt = 0
                while (true) {
                    val st = gattOp(10_000) { writeCharacteristic(g, c, data) }
                    if (st == BluetoothGatt.GATT_SUCCESS) break
                    if (++attempt >= 3) {
                        RingLog.d("ble", "write NAK status $st")
                        break
                    }
                    delay(50)
                }
            } catch (e: Exception) {
                RingLog.d("ble", "write failed: ${e.message}")
                shutdown("write failed")
                break
            }
        }
    }

    /** Run one GATT operation and wait for its callback status. */
    private suspend fun gattOp(timeoutMs: Long, start: () -> Boolean): Int = opMutex.withLock {
        if (closed) throw IOException("ring connection is closed")
        val d = CompletableDeferred<Int>()
        pending = d
        var started = start()
        var retries = 0
        while (!started && retries < 5 && !closed) {
            delay(40) // the stack is busy with a previous operation
            started = start()
            retries++
        }
        if (!started) {
            pending = null
            throw IOException("Bluetooth operation could not start ($stage)")
        }
        try {
            withTimeout(timeoutMs) { d.await() }
        } finally {
            pending = null
        }
    }

    private fun writeCharacteristic(g: BluetoothGatt, c: BluetoothGattCharacteristic, data: ByteArray): Boolean =
        if (Build.VERSION.SDK_INT >= 33) {
            g.writeCharacteristic(c, data, BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT) == BluetoothStatusCodes.SUCCESS
        } else {
            @Suppress("DEPRECATION")
            run {
                c.writeType = BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
                c.value = data
                g.writeCharacteristic(c)
            }
        }

    private fun writeDescriptor(g: BluetoothGatt, d: BluetoothGattDescriptor, value: ByteArray): Boolean =
        if (Build.VERSION.SDK_INT >= 33) {
            g.writeDescriptor(d, value) == BluetoothStatusCodes.SUCCESS
        } else {
            @Suppress("DEPRECATION")
            run {
                d.value = value
                g.writeDescriptor(d)
            }
        }

    // ── inbound ────────────────────────────────────────────────────────────────

    @Synchronized
    private fun receive(v: ByteArray) {
        if (closed) return
        if (isHistoryPayload(v)) {
            history.write(v)
            historyFrames++
            if (history.size() >= HISTORY_FLUSH_BYTES) flushHistory()
            return
        }
        flushHistory()
        if (historyFrames > 0) {
            RingLog.d("recv", "history: $historyFrames notifications")
            historyFrames = 0
        }
        deliver(v)
    }

    private fun flushHistory() {
        if (history.size() == 0) return
        val bytes = history.toByteArray()
        history.reset()
        deliver(bytes)
    }

    private fun deliver(bytes: ByteArray) {
        try {
            onFrame?.invoke(bytes)
        } catch (e: Exception) {
            RingLog.d("recv", "frame handler failed: ${e.message}")
        }
    }

    // ── teardown ───────────────────────────────────────────────────────────────

    private fun shutdown(reason: String) {
        if (closed) return
        closed = true
        writes.close()
        pending?.completeExceptionally(IOException(reason))
        synchronized(this) { history.reset() }
        val g = gatt
        gatt = null
        try {
            g?.disconnect()
            g?.close()
        } catch (_: Exception) {
        }
        scope.cancel()
        onDisconnect?.invoke(reason)
    }

    fun close() = shutdown("closed")

    companion object {
        val SERVICE: UUID = UUID.fromString("98ed0001-a541-11e4-b6a0-0002a5d5c51b")
        val WRITE: UUID = UUID.fromString("98ed0002-a541-11e4-b6a0-0002a5d5c51b")
        val NOTIFY: Set<UUID> = setOf(
            UUID.fromString("98ed0003-a541-11e4-b6a0-0002a5d5c51b"),
            UUID.fromString("98ed0004-a541-11e4-b6a0-0002a5d5c51b"),
            UUID.fromString("98ed0005-a541-11e4-b6a0-0002a5d5c51b"),
            UUID.fromString("98ed0006-a541-11e4-b6a0-0002a5d5c51b"),
        )
        val CHARGING_CASE_SERVICE: UUID = UUID.fromString("8bc5888f-c577-4f5d-857f-377354093f13")
        private val CCCD: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
        private const val HISTORY_FLUSH_BYTES = 32 * 1024

        /** Connect, discover and subscribe; throws with a readable message on failure. */
        suspend fun connect(context: Context, device: BluetoothDevice, timeoutMs: Long = 45_000): RingLink {
            val link = RingLink(context.applicationContext, device)
            try {
                withTimeout(timeoutMs) { link.open() }
            } catch (e: Exception) {
                val stage = link.stage
                link.close()
                if (e is kotlinx.coroutines.TimeoutCancellationException) {
                    throw IOException("timed out while $stage — keep the ring close (on its charger helps)")
                }
                throw e
            }
            return link
        }

        /**
         * Extended history data is `0x2f … 0x43`; legacy history packets use event tags
         * ≥ 0x41. Walk every length-prefixed packet: if even one is a reply/summary, the
         * notification must be delivered immediately (same rule as the iOS client).
         */
        fun isHistoryPayload(data: ByteArray): Boolean {
            var offset = 0
            while (offset < data.size) {
                if (offset + 2 > data.size) return false
                val tag = data[offset].toInt() and 0xff
                val length = data[offset + 1].toInt() and 0xff
                val end = offset + 2 + length
                if (end > data.size) return false
                val isHistory = tag >= 0x41 || (tag == 0x2f && length >= 1 && (data[offset + 2].toInt() and 0xff) == 0x43)
                if (!isHistory) return false
                offset = end
            }
            return offset > 0
        }
    }
}
