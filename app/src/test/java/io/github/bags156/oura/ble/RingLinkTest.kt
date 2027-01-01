package io.github.bags156.oura.ble

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RingLinkTest {
    private fun bytes(vararg v: Int) = ByteArray(v.size) { v[it].toByte() }

    @Test
    fun legacyHistoryEventsAreCoalesced() {
        // two concatenated history events (tags >= 0x41)
        assertTrue(RingLink.isHistoryPayload(bytes(0x60, 0x02, 0x01, 0x02, 0x5d, 0x01, 0x07)))
    }

    @Test
    fun extendedHistoryBundlesAreCoalesced() {
        assertTrue(RingLink.isHistoryPayload(bytes(0x2f, 0x03, 0x43, 0x00, 0x00)))
    }

    @Test
    fun repliesAndSummariesGoThroughImmediately() {
        // a 0x11 batch summary
        assertFalse(RingLink.isHistoryPayload(bytes(0x11, 0x02, 0x00, 0x00)))
        // ext reply 0x2f/0x42 (batch confirmation) is not history
        assertFalse(RingLink.isHistoryPayload(bytes(0x2f, 0x02, 0x42, 0x00)))
        // a history event followed by a summary must not be buffered
        assertFalse(RingLink.isHistoryPayload(bytes(0x60, 0x01, 0x00, 0x11, 0x01, 0x00)))
        // truncated frame
        assertFalse(RingLink.isHistoryPayload(bytes(0x60, 0x05, 0x00)))
        assertFalse(RingLink.isHistoryPayload(ByteArray(0)))
    }
}
