package io.github.bags156.oura.ble

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.ParcelUuid
import androidx.core.content.ContextCompat
import io.github.bags156.oura.ring.RingLog
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull

data class FoundDevice(
    val device: BluetoothDevice,
    val name: String?,
    val rssi: Int,
    val isChargingCase: Boolean,
    val seenAtMs: Long = System.currentTimeMillis(),
) {
    val address: String get() = device.address
}

@SuppressLint("MissingPermission")
object RingScanner {

    fun adapter(context: Context): BluetoothAdapter? =
        context.getSystemService(BluetoothManager::class.java)?.adapter

    /** The runtime permissions Bluetooth needs on this Android version. */
    fun requiredPermissions(): Array<String> =
        if (Build.VERSION.SDK_INT >= 31) {
            arrayOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }

    fun hasPermissions(context: Context): Boolean =
        requiredPermissions().all { ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED }

    /**
     * Rings (and, with [includeCase], Ring 5 charging cases) advertising nearby. The
     * ring's advertisement carries the Oura service UUID, so an OS-side filter works
     * and keeps scanning allowed with the screen off.
     */
    fun scan(context: Context, includeCase: Boolean = false): Flow<FoundDevice> = callbackFlow {
        val scanner = adapter(context)?.bluetoothLeScanner
            ?: throw IOException("Bluetooth is off")
        val filters = buildList {
            add(ScanFilter.Builder().setServiceUuid(ParcelUuid(RingLink.SERVICE)).build())
            if (includeCase) add(ScanFilter.Builder().setServiceUuid(ParcelUuid(RingLink.CHARGING_CASE_SERVICE)).build())
        }
        val settings = ScanSettings.Builder()
            .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
            .setCallbackType(ScanSettings.CALLBACK_TYPE_ALL_MATCHES)
            .build()
        val cb = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                val uuids = result.scanRecord?.serviceUuids.orEmpty().map { it.uuid }
                val name = result.scanRecord?.deviceName ?: result.device.name
                val isCase = RingLink.CHARGING_CASE_SERVICE in uuids || (name?.contains("case", ignoreCase = true) == true)
                if (isCase && !includeCase) return
                trySend(FoundDevice(result.device, name, result.rssi, isCase))
            }

            override fun onScanFailed(errorCode: Int) {
                close(IOException("Bluetooth scan failed (code $errorCode)"))
            }
        }
        scanner.startScan(filters, settings, cb)
        RingLog.d("scan", "scanning (case=$includeCase)")
        awaitClose {
            runCatching { scanner.stopScan(cb) }
        }
    }

    /**
     * The paired ring as a [BluetoothDevice]: the bonded entry when Android knows it
     * (it carries the right address type), otherwise found by scanning.
     */
    suspend fun findRing(context: Context, address: String?, scanTimeoutMs: Long = 25_000): BluetoothDevice {
        val adapter = adapter(context) ?: throw IOException("This phone has no Bluetooth")
        if (!adapter.isEnabled) throw IOException("Bluetooth is off")
        if (address != null) {
            adapter.bondedDevices?.firstOrNull { it.address.equals(address, ignoreCase = true) }?.let { return it }
        }
        val found = withTimeoutOrNull(scanTimeoutMs) {
            scan(context).first { address == null || it.address.equals(address, ignoreCase = true) }
        }
        if (found != null) return found.device
        if (address != null) {
            // Not advertising right now: a direct connect may still reach it.
            return adapter.getRemoteDevice(address)
        }
        throw IOException("No ring found nearby — put it on its charger next to the phone")
    }

    /** Bond (Bluetooth-pair) with the ring; returns true when bonded. */
    suspend fun bond(context: Context, device: BluetoothDevice, timeoutMs: Long = 40_000): Boolean {
        if (device.bondState == BluetoothDevice.BOND_BONDED) return true
        val done = CompletableDeferred<Boolean>()
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, intent: Intent) {
                val d: BluetoothDevice? = if (Build.VERSION.SDK_INT >= 33) {
                    intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE, BluetoothDevice::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE)
                }
                if (d?.address != device.address) return
                when (intent.getIntExtra(BluetoothDevice.EXTRA_BOND_STATE, BluetoothDevice.ERROR)) {
                    BluetoothDevice.BOND_BONDED -> done.complete(true)
                    BluetoothDevice.BOND_NONE -> done.complete(false)
                }
            }
        }
        ContextCompat.registerReceiver(
            context,
            receiver,
            IntentFilter(BluetoothDevice.ACTION_BOND_STATE_CHANGED),
            ContextCompat.RECEIVER_EXPORTED,
        )
        return try {
            if (!device.createBond()) {
                RingLog.d("ble", "createBond refused (state ${device.bondState})")
                device.bondState == BluetoothDevice.BOND_BONDED
            } else {
                withTimeout(timeoutMs) { done.await() }
            }
        } catch (e: Exception) {
            RingLog.d("ble", "bonding did not finish: ${e.message}")
            false
        } finally {
            runCatching { context.unregisterReceiver(receiver) }
        }
    }

    /** Remove Android's bond with the ring (hidden API; best effort). */
    fun removeBond(device: BluetoothDevice): Boolean =
        runCatching {
            device.javaClass.getMethod("removeBond").invoke(device) as? Boolean ?: false
        }.getOrDefault(false)
}
