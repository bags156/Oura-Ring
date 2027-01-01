package io.github.bags156.oura.signals

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.content.pm.Signature
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Build
import io.github.bags156.oura.data.Repository
import java.security.MessageDigest
import java.time.LocalDate

/**
 * Shares today's readiness, sleep, activity and steps with your launcher's "Your apps" block. Only the launcher can read it,
 * checked by package and signing key, and it never leaves the phone. Demo data is never shared.
 */
class SignalsProvider : ContentProvider() {
    override fun onCreate(): Boolean = true

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?, args: Array<out String>?, sort: String?): Cursor {
        val cursor = MatrixCursor(COLUMNS)
        val context = context ?: return cursor
        if (!isLauncher(context, callingPackage) || !Repository.ready || Repository.prefs.demoMode) return cursor
        val now = System.currentTimeMillis()
        DaySignals.of(Repository.latestView(), LocalDate.now().toString()).forEach { s ->
            cursor.addRow(arrayOf<Any?>(s.id, s.title, s.value, s.detail, s.state, s.progress, null, now))
        }
        return cursor
    }

    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = 0

    companion object {
        private val COLUMNS = arrayOf("id", "title", "value", "detail", "state", "progress", "action", "updated")
        const val LAUNCHER_PACKAGE = "dev.bags156.launcher"
        /** SHA-256 of the launcher's signing certificate (its open release key). */
        const val LAUNCHER_CERT_SHA256 = "ae894c0cd278367179951167c2ac022e83fe1be3b76427b9867e038b45199259"

        fun uri(context: Context): Uri = Uri.parse("content://${context.packageName}.signals/signals")

        /** Tells the launcher today's numbers may have changed. */
        fun changed(context: Context) {
            runCatching { context.contentResolver.notifyChange(uri(context), null) }
        }

        fun isLauncher(context: Context, caller: String?): Boolean {
            if (caller != LAUNCHER_PACKAGE) return false
            return runCatching {
                val pm = context.packageManager
                val signers: Array<Signature>? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    pm.getPackageInfo(caller, PackageManager.GET_SIGNING_CERTIFICATES).signingInfo?.apkContentsSigners
                } else {
                    @Suppress("DEPRECATION")
                    pm.getPackageInfo(caller, PackageManager.GET_SIGNATURES).signatures
                }
                signers.orEmpty().any { sha256(it.toByteArray()) == LAUNCHER_CERT_SHA256 }
            }.getOrDefault(false)
        }

        internal fun sha256(bytes: ByteArray): String =
            MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    }
}
