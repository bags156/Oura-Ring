package io.github.bags156.oura.ring

import android.util.Log
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** A small in-memory diagnostics log (shown under Ring → Diagnostics, copyable). */
object RingLog {
    private const val MAX = 600
    private val fmt = SimpleDateFormat("HH:mm:ss.SSS", Locale.US)
    private val lines = ArrayDeque<String>()
    private val _flow = MutableStateFlow<List<String>>(emptyList())
    val flow: StateFlow<List<String>> = _flow

    @Synchronized
    fun d(tag: String, msg: String) {
        Log.d("Ring/$tag", msg)
        lines.addLast("${fmt.format(Date())} $tag: $msg")
        while (lines.size > MAX) lines.removeFirst()
        _flow.value = lines.toList()
    }

    @Synchronized
    fun text(): String = lines.joinToString("\n")
}
