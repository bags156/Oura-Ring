package io.github.bags156.oura.data

import android.content.Context
import android.content.Intent
import android.net.Uri
import io.github.bags156.oura.core.cloudCarryOver
import io.github.bags156.oura.core.cloudForgetWindow
import io.github.bags156.oura.core.cloudRebuild
import io.github.bags156.oura.core.cloudStore
import io.github.bags156.oura.ring.RingLog
import java.io.IOException
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.URL
import java.net.URLDecoder
import java.net.URLEncoder
import java.security.SecureRandom
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONObject

/**
 * "Use with the Oura app": the Oura app keeps the ring; this reads your numbers from
 * the official Oura API (v2) and stores them for the app's screens.
 *
 * Sign-in is standard OAuth2 with your own (free) Oura API application: you paste its
 * client ID and secret once, sign in to Oura in the browser, and Oura sends the browser
 * back to `http://localhost:47213/callback`, which this app answers for that one
 * request. Tokens are kept encrypted on the phone (Android Keystore) and refreshed
 * automatically; nothing goes anywhere but Oura.
 */
object OuraCloud {
    const val PORT = 47213
    const val REDIRECT_URI = "http://localhost:$PORT/callback"
    const val PORTAL_URL = "https://developer.ouraring.com/applications"
    private const val AUTHORIZE = "https://cloud.ouraring.com/oauth/authorize"
    /**
     * Where tokens come from. Apps made on Oura's newer portal (developer.ouraring.com) only get
     * tokens from moi.ouraring.com; older apps work there too, and the documented
     * api.ouraring.com endpoint is kept as a fallback. A code the wrong endpoint rejects can be
     * revoked, so the one that works for most apps goes first.
     */
    private val TOKEN_URLS = listOf(
        "https://moi.ouraring.com/oauth/v2/ext/oauth-token",
        "https://api.ouraring.com/oauth/token",
    )
    private const val REVOKE = "https://api.ouraring.com/oauth/revoke"
    private const val API = "https://api.ouraring.com/v2/usercollection/"

    /** Newer scope names first; older API apps only know the classic set. */
    val SCOPE_SETS = listOf(
        "email personal daily heartrate workout tag session spo2 ring_configuration stress heart_health",
        "email personal daily heartrate workout tag session spo2Daily",
    )

    data class State(
        val busy: Boolean = false,
        val phase: String = "",
        val detail: String = "",
        /** 0..1 while fetching */
        val progress: Float? = null,
    )

    private val _state = MutableStateFlow(State())
    val state: StateFlow<State> = _state
    private val lock = Mutex()
    private lateinit var secrets: SecretStore

    fun init(context: Context) {
        secrets = SecretStore(context.applicationContext)
    }

    // ── credentials & tokens ────────────────────────────────────────────────

    val clientId: String? get() = secrets.get("client_id")
    fun hasCredentials(): Boolean = secrets.has("client_id") && secrets.has("client_secret")
    fun signedIn(): Boolean = secrets.has("refresh_token") || secrets.has("access_token")
    val email: String? get() = secrets.get("email")
    val grantedScopes: String? get() = secrets.get("scopes")

    fun saveCredentials(id: String, secret: String) {
        secrets.put("client_id", id.trim())
        secrets.put("client_secret", secret.trim())
        // A new API app may belong to the other portal: try the endpoints in order again.
        secrets.put("token_url", null)
    }

    private fun saveTokens(j: JSONObject) {
        val access = j.optString("access_token").takeIf { it.isNotBlank() } ?: throw CloudException("Oura didn't return a token")
        secrets.put("access_token", access)
        j.optString("refresh_token").takeIf { it.isNotBlank() }?.let { secrets.put("refresh_token", it) }
        val expiresIn = j.optLong("expires_in", 86_400L)
        secrets.put("expires_at", (System.currentTimeMillis() / 1000 + expiresIn).toString())
    }

    /** Forget the sign-in (the API app's ID and secret stay, to sign in again). */
    suspend fun signOut() = withContext(Dispatchers.IO) {
        secrets.get("access_token")?.let { token ->
            runCatching {
                val c = URL("$REVOKE?access_token=${enc(token)}").openConnection() as HttpURLConnection
                c.connectTimeout = 10_000
                c.readTimeout = 10_000
                c.responseCode
                c.disconnect()
            }
        }
        listOf("access_token", "refresh_token", "expires_at", "email", "scopes").forEach { secrets.put(it, null) }
        Repository.prefs.cloudBackfilled = false
        Repository.prefs.lastCloudError = null
    }

    fun forgetEverything() {
        secrets.clear()
        Repository.prefs.cloudBackfilled = false
    }

    /**
     * Asks for tokens: first where it worked last time, then the other endpoint if that one turns
     * the app down or can't be reached. Remembers the one that answered, for refreshes.
     */
    private fun tokenRequest(form: Map<String, String>): JSONObject {
        val saved = secrets.get("token_url")?.takeIf { it in TOKEN_URLS }
        val order = listOfNotNull(saved) + TOKEN_URLS.filterNot { it == saved }
        // A refusal says more than a timeout, so it's the one reported when both fail.
        var refusal: CloudException? = null
        var failure: Throwable? = null
        for (round in 0..1) {
            // A second round only when every endpoint dropped the connection, after a short pause.
            if (round == 1) {
                if (refusal != null) break
                Thread.sleep(2_000)
            }
            for (url in order) {
                try {
                    val j = tokenRequestAt(url, form)
                    secrets.put("token_url", url)
                    return j
                } catch (e: CloudException) {
                    if (refusal == null) refusal = e
                    failure = e
                } catch (e: IOException) {
                    failure = e
                }
                RingLog.d("cloud", "token endpoint ${URL(url).host} failed: ${failure?.message}")
            }
        }
        throw refusal ?: failure ?: CloudException("Oura sign-in failed")
    }

    private fun tokenRequestAt(endpoint: String, form: Map<String, String>): JSONObject {
        val c = URL(endpoint).openConnection() as HttpURLConnection
        try {
            c.requestMethod = "POST"
            c.doOutput = true
            c.connectTimeout = 15_000
            c.readTimeout = 20_000
            c.setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
            c.setRequestProperty("Accept", "application/json")
            val body = form.entries.joinToString("&") { "${enc(it.key)}=${enc(it.value)}" }
            c.outputStream.use { it.write(body.toByteArray()) }
            val code = c.responseCode
            val text = (if (code in 200..299) c.inputStream else c.errorStream)?.bufferedReader()?.use { it.readText() }.orEmpty()
            if (code !in 200..299) {
                val err = runCatching { JSONObject(text) }.getOrNull()
                val what = err?.optString("error_description")?.takeIf { it.isNotBlank() } ?: err?.optString("error")?.takeIf { it.isNotBlank() } ?: "HTTP $code"
                if (code == 400 || code == 401) throw SignedOutException("Oura refused the sign-in ($what)")
                throw CloudException("Oura sign-in failed ($what)")
            }
            return JSONObject(text)
        } finally {
            c.disconnect()
        }
    }

    private fun refreshTokens() {
        val refresh = secrets.get("refresh_token") ?: throw SignedOutException("Sign in to Oura again")
        val j = tokenRequest(
            mapOf(
                "grant_type" to "refresh_token",
                "refresh_token" to refresh,
                "client_id" to (clientId ?: throw SignedOutException("Missing client ID")),
                "client_secret" to (secrets.get("client_secret") ?: throw SignedOutException("Missing client secret")),
            ),
        )
        saveTokens(j)
    }

    private fun accessToken(): String {
        val exp = secrets.get("expires_at")?.toLongOrNull() ?: 0L
        if (exp - System.currentTimeMillis() / 1000 < 300 && secrets.has("refresh_token")) refreshTokens()
        return secrets.get("access_token") ?: throw SignedOutException("Sign in to Oura")
    }

    // ── sign-in ─────────────────────────────────────────────────────────────

    /**
     * Opens Oura's sign-in page in the browser and waits (up to 5 minutes) for it to
     * come back to localhost. Tries the newer scope names, then the classic ones.
     */
    suspend fun signIn(context: Context): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val id = clientId ?: throw CloudException("Enter your Oura API app's client ID first")
            val secret = secrets.get("client_secret") ?: throw CloudException("Enter the client secret first")
            _state.value = State(true, "Signing in", "Waiting for Oura in your browser…")
            try {
                var granted: String? = null
                var code: String? = null
                for (scopes in SCOPE_SETS) {
                    val nonce = randomHex(16)
                    val url = Uri.parse(AUTHORIZE).buildUpon()
                        .appendQueryParameter("response_type", "code")
                        .appendQueryParameter("client_id", id)
                        .appendQueryParameter("redirect_uri", REDIRECT_URI)
                        .appendQueryParameter("scope", scopes)
                        .appendQueryParameter("state", nonce)
                        .build()
                    val q = awaitCallback(nonce) {
                        context.startActivity(Intent(Intent.ACTION_VIEW, url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    }
                    val err = q["error"]
                    if (err == "invalid_scope") continue
                    if (err != null) throw CloudException(if (err == "access_denied") "Sign-in was cancelled" else "Oura said: ${q["error_description"] ?: err}")
                    code = q["code"] ?: throw CloudException("Oura didn't send a sign-in code")
                    granted = q["scope"] ?: scopes
                    break
                }
                if (code == null) throw CloudException("Your Oura API app doesn't allow the data scopes. Tick them all in the developer portal.")
                _state.value = State(true, "Signing in", "Exchanging the code…")
                saveTokens(
                    tokenRequest(
                        mapOf(
                            "grant_type" to "authorization_code",
                            "code" to code,
                            "redirect_uri" to REDIRECT_URI,
                            "client_id" to id,
                            "client_secret" to secret,
                        ),
                    ),
                )
                secrets.put("scopes", granted)
                runCatching { JSONObject(get("personal_info", emptyMap())).optString("email").takeIf { it.isNotBlank() } }
                    .getOrNull()?.let { secrets.put("email", it) }
                Repository.prefs.lastCloudError = null
            } finally {
                _state.value = State()
            }
        }.onFailure { RingLog.d("cloud", "sign-in failed: ${it.message}") }
    }

    /** Listen on localhost (IPv4 and IPv6) for the one redirect back from Oura. */
    private suspend fun awaitCallback(expectState: String, open: () -> Unit): Map<String, String> = withContext(Dispatchers.IO) {
        val sockets = listOfNotNull(
            runCatching { ServerSocket(PORT, 8, InetAddress.getByName("127.0.0.1")) }.getOrNull(),
            runCatching { ServerSocket(PORT, 8, InetAddress.getByName("::1")) }.getOrNull(),
        )
        if (sockets.isEmpty()) throw CloudException("Couldn't open the sign-in callback on port $PORT — is another app using it?")
        try {
            val result = CompletableDeferred<Map<String, String>>()
            coroutineScope {
                val jobs = sockets.map { ss ->
                    launch(Dispatchers.IO) {
                        ss.soTimeout = 500
                        while (isActive && !result.isCompleted) {
                            val s = try {
                                ss.accept()
                            } catch (e: SocketTimeoutException) {
                                continue
                            } catch (e: IOException) {
                                break
                            }
                            runCatching { s.use { answer(it, expectState) } }.getOrNull()?.let { result.complete(it) }
                        }
                    }
                }
                open()
                try {
                    withTimeout(5 * 60_000L) { result.await() }
                } catch (e: kotlinx.coroutines.TimeoutCancellationException) {
                    throw CloudException("Sign-in timed out — try again")
                } finally {
                    jobs.forEach { it.cancel() }
                }
            }
        } finally {
            sockets.forEach { runCatching { it.close() } }
        }
    }

    /** Answer one HTTP request; returns the query when it's our callback. */
    private fun answer(s: Socket, expectState: String): Map<String, String>? {
        s.soTimeout = 5000
        val reader = s.getInputStream().bufferedReader()
        val line = reader.readLine() ?: return null
        while (true) {
            val h = reader.readLine() ?: break
            if (h.isEmpty()) break
        }
        val target = line.split(' ').getOrNull(1) ?: return null
        val path = target.substringBefore('?')
        val out = s.getOutputStream()
        fun reply(status: String, html: String) {
            val bytes = html.toByteArray()
            out.write("HTTP/1.1 $status\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n".toByteArray())
            out.write(bytes)
            out.flush()
        }
        if (path != "/callback") {
            reply("404 Not Found", "")
            return null
        }
        val q = target.substringAfter('?', "").split('&').filter { '=' in it }.associate {
            URLDecoder.decode(it.substringBefore('='), "UTF-8") to URLDecoder.decode(it.substringAfter('='), "UTF-8")
        }
        if (q["state"] != expectState) {
            reply("400 Bad Request", page("This sign-in link is out of date", "Go back to the app and tap “Sign in with Oura” again."))
            return null
        }
        val ok = q["code"] != null
        reply(
            "200 OK",
            if (ok) page("Signed in to Oura", "You can go back to the app — it's fetching your data now.")
            else page("Not signed in", "Oura said: ${(q["error_description"] ?: q["error"] ?: "unknown error").replace("<", "&lt;")}"),
        )
        return q
    }

    private fun page(title: String, text: String) = """
        <!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1">
        <title>$title</title><style>
        body{background:#0f1115;color:#e9ecf1;font:17px/1.5 system-ui,sans-serif;margin:0;padding:48px 28px}
        h1{font-weight:500;font-size:26px} p{color:#9aa3b2} a{display:inline-block;margin-top:24px;padding:14px 22px;border-radius:24px;background:#8fb8ff;color:#0f1115;text-decoration:none;font-weight:600}
        </style></head><body><h1>$title</h1><p>$text</p><a href="bags156oura://signed-in">Back to the app</a>
        <script>setTimeout(function(){location.href='bags156oura://signed-in'},400)</script></body></html>
    """.trimIndent()

    // ── API ────────────────────────────────────────────────────────────────

    private fun get(path: String, params: Map<String, String>, retried: Boolean = false): String {
        val token = accessToken()
        val query = params.entries.joinToString("&") { "${enc(it.key)}=${enc(it.value)}" }
        val c = URL(API + path + if (query.isEmpty()) "" else "?$query").openConnection() as HttpURLConnection
        try {
            c.connectTimeout = 20_000
            c.readTimeout = 90_000
            c.setRequestProperty("Authorization", "Bearer $token")
            c.setRequestProperty("Accept", "application/json")
            val code = c.responseCode
            if (code in 200..299) return c.inputStream.bufferedReader().use { it.readText() }
            val err = c.errorStream?.bufferedReader()?.use { it.readText() }.orEmpty().take(300)
            when (code) {
                401 -> {
                    if (!retried && secrets.has("refresh_token")) {
                        refreshTokens()
                        return get(path, params, retried = true)
                    }
                    throw SignedOutException("Oura signed you out — sign in again")
                }
                403 -> throw HttpException(code, "Oura refused access to $path. The Oura API needs an active Oura Membership, and the scope ticked in your API app.")
                404 -> throw HttpException(code, "Not found: $path")
                429 -> throw HttpException(code, "Oura's rate limit — try again in a few minutes")
                else -> throw HttpException(code, "Oura API error $code on $path ${err.take(120)}")
            }
        } finally {
            c.disconnect()
        }
    }

    /** All pages of a collection, as raw response bodies. */
    private fun fetchAll(path: String, params: Map<String, String>): List<String> {
        val pages = mutableListOf<String>()
        var next: String? = null
        var guard = 0
        do {
            val body = get(path, if (next == null) params else params + ("next_token" to next))
            pages += body
            next = runCatching { JSONObject(body).optString("next_token").takeIf { it.isNotBlank() && it != "null" } }.getOrNull()
        } while (next != null && ++guard < 200)
        return pages
    }

    private class Item(val name: String, val required: Boolean, val kind: Kind, val paths: List<String> = listOf(name))

    private enum class Kind { Daily, Stream, Single, Undated }

    private val ITEMS = listOf(
        Item("daily_readiness", true, Kind.Daily),
        Item("daily_sleep", true, Kind.Daily),
        Item("sleep", true, Kind.Daily),
        Item("daily_activity", true, Kind.Daily),
        Item("daily_stress", false, Kind.Daily),
        Item("daily_resilience", false, Kind.Daily),
        Item("daily_spo2", false, Kind.Daily),
        Item("vo2_max", false, Kind.Daily, listOf("vO2_max", "vo2_max")),
        Item("daily_cardiovascular_age", false, Kind.Daily),
        Item("workout", false, Kind.Daily),
        Item("rest_mode_period", false, Kind.Daily),
        Item("heartrate", false, Kind.Stream),
        Item("ring_battery_level", false, Kind.Stream),
        Item("personal_info", false, Kind.Single),
        Item("ring_configuration", false, Kind.Undated),
    )

    /**
     * Fetch from Oura and rebuild the screens. The first sync goes back
     * [Prefs.cloudBackfillDays]; later ones re-read the last 10 days (Oura revises
     * recent scores) and the newest heart rate.
     */
    suspend fun sync(context: Context, full: Boolean = false): Result<String> = withContext(Dispatchers.IO) {
        if (!lock.tryLock()) return@withContext Result.failure(CloudException("Already syncing"))
        val prefs = Repository.prefs
        val journal = Repository.cloudJournalPath
        try {
            runCatching {
                val backfill = full || !prefs.cloudBackfilled
                val today = LocalDate.now()
                val from = today.minusDays(if (backfill) prefs.cloudBackfillDays.toLong() else 10L)
                val now = Instant.now()
                val dateParams = mapOf("start_date" to from.toString(), "end_date" to today.plusDays(1).toString())
                val tz = Repository.tzHours()
                val skipped = mutableListOf<String>()
                var docs = 0
                ITEMS.forEachIndexed { i, item ->
                    _state.value = State(true, if (backfill) "Fetching your Oura history" else "Syncing with Oura", label(item.name), i / ITEMS.size.toFloat())
                    val params = when (item.kind) {
                        Kind.Daily -> dateParams
                        Kind.Stream -> {
                            val days = if (backfill) 14L else 3L
                            mapOf("start_datetime" to iso(now.minusSeconds(days * 86_400)), "end_datetime" to iso(now))
                        }
                        else -> emptyMap()
                    }
                    var pages: List<String>? = null
                    var lastErr: Throwable? = null
                    for (path in item.paths) {
                        try {
                            pages = when (item.kind) {
                                Kind.Single -> listOf(get(path, params))
                                // long histories in 90-day windows: smaller responses, and within any range limit
                                Kind.Daily -> windows(from, today.plusDays(1)).flatMap { (a, b) ->
                                    fetchAll(path, mapOf("start_date" to a.toString(), "end_date" to b.toString()))
                                }
                                else -> fetchAll(path, params)
                            }
                            break
                        } catch (e: HttpException) {
                            lastErr = e
                            if (e.code != 404) break
                        }
                    }
                    if (pages == null) {
                        val e = lastErr ?: CloudException("No data")
                        if (item.required || e is SignedOutException) throw e
                        skipped += item.name
                        RingLog.d("cloud", "skipped ${item.name}: ${e.message}")
                        return@forEachIndexed
                    }
                    if (item.kind == Kind.Daily) cloudForgetWindow(journal, item.name, from.toString())
                    for (p in pages) docs += cloudStore(journal, item.name, p, tz).toInt()
                }
                _state.value = State(true, "Updating", "Building your days…", 1f)
                val status = JSONObject(cloudRebuild(journal, tz))
                // Teach direct ring mode what the account just showed: history, nights, calibration
                // and the staging model, refit only when something changed.
                _state.value = State(true, "Updating", "Learning from your Oura scores…", 1f)
                runCatching { JSONObject(cloudCarryOver(Repository.realJournalPath, Repository.realDbPath, journal)) }
                    .onSuccess { r -> RingLog.d("cloud", if (r.optBoolean("carried")) "direct mode tuned to ${r.optJSONObject("import")?.optInt("days")} days" else "direct mode: ${r.optString("reason")}") }
                    .onFailure { e -> RingLog.d("cloud", "carry over failed: ${e.message}") }
                if (backfill) prefs.cloudBackfilled = true
                prefs.lastCloudSyncUnix = System.currentTimeMillis() / 1000
                prefs.lastCloudError = null
                RingLog.d("cloud", "synced $docs documents; ${status.optInt("days")} days; skipped $skipped")
                status.put("skipped", org.json.JSONArray(skipped)).toString()
            }.onFailure { e ->
                prefs.lastCloudError = readable(e)
                if (e is SignedOutException) {
                    listOf("access_token", "refresh_token", "expires_at").forEach { secrets.put(it, null) }
                }
                RingLog.d("cloud", "sync failed: ${e.message}")
            }
        } finally {
            _state.value = State()
            lock.unlock()
            Repository.refresh()
        }
    }

    private fun windows(from: LocalDate, until: LocalDate, days: Long = 90): List<Pair<LocalDate, LocalDate>> {
        val out = mutableListOf<Pair<LocalDate, LocalDate>>()
        var a = from
        while (a < until) {
            val b = minOf(a.plusDays(days), until)
            out += a to b
            a = b
        }
        return out
    }

    fun readable(e: Throwable): String = when (e) {
        is CloudException -> e.message ?: "Oura error"
        is java.net.UnknownHostException, is java.net.ConnectException -> "No connection to Oura. Check that the phone is online and try again."
        is SocketTimeoutException -> "Oura didn't answer in time. Try again in a minute."
        is IOException -> "Network error: ${e.message}"
        else -> e.message ?: e.javaClass.simpleName
    }

    private fun label(name: String) = when (name) {
        "daily_readiness" -> "Readiness"
        "daily_sleep" -> "Sleep scores"
        "sleep" -> "Sleep sessions & stages"
        "daily_activity" -> "Activity"
        "daily_stress" -> "Stress"
        "daily_resilience" -> "Resilience"
        "daily_spo2" -> "Blood oxygen"
        "vo2_max" -> "VO₂ max"
        "daily_cardiovascular_age" -> "Cardiovascular age"
        "workout" -> "Workouts"
        "rest_mode_period" -> "Rest mode"
        "heartrate" -> "Heart rate"
        "ring_battery_level" -> "Ring battery"
        "personal_info" -> "Profile"
        else -> "Ring"
    }

    private fun iso(t: Instant) = DateTimeFormatter.ISO_OFFSET_DATE_TIME.format(t.atOffset(ZoneOffset.UTC).withNano(0))
    private fun enc(s: String) = URLEncoder.encode(s, "UTF-8")
    private fun randomHex(n: Int) = ByteArray(n).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }
}

open class CloudException(message: String) : Exception(message)
class SignedOutException(message: String) : CloudException(message)
class HttpException(val code: Int, message: String) : CloudException(message)
