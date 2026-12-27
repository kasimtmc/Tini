package com.plyg.tini

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentResolver
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.graphics.drawable.Icon
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.ext.SdkExtensions
import android.provider.MediaStore
import android.provider.Settings
import android.util.Size
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * What the Rust side (app/src/platform/android.rs) calls for Android's music: the library's rows, the permission,
 * covers, the app's folders. Text crosses as UTF-8 byte arrays (KompozR's way). The natives are
 * `Java_com_plyg_tini_TiniBridge_*` exports of libtini.so.
 */
object TiniBridge {
    /** The activity, while Tını has its screen (not when Konrul started it without one). */
    private lateinit var activity: Activity
    /** The application's context: what every call that needs no screen uses. */
    private lateinit var app: Context
    private var observer: ContentObserver? = null

    /**
     * Rust told the bridge is there (once a process), without a screen as well as with one: Konrul's message started
     * Tını ([AppMessageReceiver]), or its activity is made ([init]). On the main thread.
     */
    fun start(context: Context) {
        if (::app.isInitialized) return
        app = context.applicationContext ?: context
        cancelOldQuestions()
        nativeInit(this)
    }

    fun init(activity: Activity) {
        this.activity = activity
        start(activity)
        observer?.let { app.contentResolver.unregisterContentObserver(it) }
        val o = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                // (Rust waits for the rest of a burst before reading again)
                nativeLibraryChanged()
            }
        }
        app.contentResolver.registerContentObserver(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, true, o)
        observer = o
    }

    /**
     * Back in front: the library read again (what changed while away, a permission changed in the settings); Rust
     * told (a question is asked by its dialog alone now), and the notifications' permission asked if a question
     * needed it while away.
     */
    fun resumed() {
        if (!::activity.isInitialized) return
        nativeInFront(true)
        nativeLibraryChanged()
        if (notificationsWanted && Build.VERSION.SDK_INT >= 33 &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationsWanted = false
            activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATIONS_REQUEST)
        }
    }

    /** No longer in front: a question is asked by a notification too. */
    fun paused() {
        if (!::activity.isInitialized) return
        nativeInFront(false)
    }

    // ---- whether another device may control Tını: a notification with Allow and Refuse while Tını is away ----

    private const val QUESTION_CHANNEL = "remote_control"
    private const val QUESTION_TAG = "question"
    private const val NOTIFICATIONS_REQUEST = 2
    const val EXTRA_QUESTION = "com.plyg.tini.extra.QUESTION"
    const val EXTRA_ALLOW = "com.plyg.tini.extra.ALLOW"
    const val EXTRA_DEVICE = "com.plyg.tini.extra.DEVICE"

    private var oldQuestionsCancelled = false

    /** A question needed the notifications' permission while Tını was away: asked as it comes to the front. */
    @Volatile private var notificationsWanted = false

    /** The notification id of question `id` (Rust's ids are 62-bit, new in each run). */
    private fun notificationId(id: Long): Int = (id xor (id ushr 32)).toInt()

    /**
     * The questions' notifications of an earlier run taken away as Tını starts: their questions are gone (Rust
     * ignores their buttons anyway, their ids and devices not this run's questions').
     */
    private fun cancelOldQuestions() {
        // (once a process: an activity made again in it keeps this run's questions)
        if (oldQuestionsCancelled) return
        oldQuestionsCancelled = true
        val manager = app.getSystemService(NotificationManager::class.java) ?: return
        try {
            manager.activeNotifications.filter { it.tag == QUESTION_TAG }.forEach { manager.cancel(QUESTION_TAG, it.id) }
        } catch (e: Exception) {
            android.util.Log.i("tini", "trust: old questions not taken away (${e.javaClass.simpleName})")
        }
    }

    /**
     * Question `id` about `device` (`device`, `question`, its buttons `allow` and `refuse`: UTF-8) as a notification
     * on its own channel; its buttons answer through QuestionAnswerReceiver with the question's id and device (in
     * explicit, immutable intents), a tap on it opens Tını (whose dialog asks it too). Without the permission
     * (Android 13+), nothing is shown: the permission is asked as Tını next comes to the front, and its dialog asks the
     * question then. From any thread.
     */
    fun ask(id: Long, device: ByteArray, question: ByteArray, allow: ByteArray, refuse: ByteArray) {
        if (!::app.isInitialized) return
        val context = app
        if (Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationsWanted = true
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(QUESTION_CHANNEL, context.getString(R.string.question_channel), NotificationManager.IMPORTANCE_HIGH)
        )
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val text = String(question)
        val notification = Notification.Builder(context, QUESTION_CHANNEL)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle(context.getString(R.string.app_name))
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setCategory(Notification.CATEGORY_RECOMMENDATION)
            .setContentIntent(open)
            .setAutoCancel(true)
            .addAction(Notification.Action.Builder(null as Icon?, String(allow), answer(context, id, device, true)).build())
            .addAction(Notification.Action.Builder(null as Icon?, String(refuse), answer(context, id, device, false)).build())
            .build()
        manager.notify(QUESTION_TAG, notificationId(id), notification)
    }

    /**
     * A button of question `id`'s notification: an explicit, immutable intent carrying the question's id and device;
     * its data names the question and the button, so no two buttons' intents are the same one.
     */
    private fun answer(context: Context, id: Long, device: ByteArray, allow: Boolean): PendingIntent {
        val intent = Intent(context, QuestionAnswerReceiver::class.java)
            .setData(Uri.parse("tini-question://$id/${if (allow) "allow" else "refuse"}"))
            .putExtra(EXTRA_QUESTION, id)
            .putExtra(EXTRA_DEVICE, device)
            .putExtra(EXTRA_ALLOW, allow)
        return PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    /** Question `id`'s notification taken away (answered in the dialog, or by its button). */
    fun unask(id: Long) {
        val context = if (::app.isInitialized) app else return
        context.getSystemService(NotificationManager::class.java)?.cancel(QUESTION_TAG, notificationId(id))
    }

    /**
     * A button of question `id`'s notification, about `device` (UTF-8), pressed (on the main thread): the
     * notification taken away, Rust told (which takes it only if that question of that device is still asked). Tını's
     * process started anew for the button has no question to answer (Rust not loaded): only the notification goes.
     */
    fun answered(context: Context, id: Long, device: ByteArray, allow: Boolean) {
        context.getSystemService(NotificationManager::class.java)?.cancel(QUESTION_TAG, notificationId(id))
        if (::app.isInitialized) nativeAnswered(id, device, allow)
    }

    fun permissionsResult() {
        nativeLibraryChanged()
    }

    // ---- the permission: 0 not asked (or asked and refused once), 1 granted, 2 refused for good ----

    private val audioPermission: String
        get() = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO
            else Manifest.permission.READ_EXTERNAL_STORAGE

    private val prefs get() = app.getSharedPreferences("tini", Context.MODE_PRIVATE)

    fun permissionState(): Int {
        if (app.checkSelfPermission(audioPermission) == PackageManager.PERMISSION_GRANTED) return 1
        // (no screen: nothing to explain; the screen asks when it comes)
        if (!::activity.isInitialized) return 0
        // Asked before and Android no longer explains why (refused twice, or "don't ask again"): its settings only.
        if (prefs.getBoolean("asked", false) && !activity.shouldShowRequestPermissionRationale(audioPermission)) return 2
        return 0
    }

    fun requestPermission() {
        prefs.edit().putBoolean("asked", true).apply()
        activity.runOnUiThread { activity.requestPermissions(arrayOf(audioPermission), 1) }
    }

    fun openAppSettings() {
        val settings = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", app.packageName, null))
        activity.runOnUiThread { activity.startActivity(settings) }
    }

    // ---- the library ----

    private fun clean(s: String?): String = (s ?: "").replace('\t', ' ').replace('\n', ' ').replace('\r', ' ')

    /**
     * The music, one row each, the 19 fields of tini-library's Track in its order, tab-separated (its rows.rs reads
     * them): id, uri, path, name, mime, size, date added (ms), title, artist, album, album id, album artist, track
     * (raw: disc·1000 + number), disc, duration (ms), year, sample rate, bits per sample, bitrate. Unknown is empty.
     */
    fun queryAudio(): ByteArray {
        val columns = mutableListOf(
            MediaStore.Audio.Media._ID, MediaStore.Audio.Media.RELATIVE_PATH, MediaStore.Audio.Media.DISPLAY_NAME,
            MediaStore.Audio.Media.MIME_TYPE, MediaStore.Audio.Media.SIZE, MediaStore.Audio.Media.DATE_ADDED,
            MediaStore.Audio.Media.TITLE, MediaStore.Audio.Media.ARTIST, MediaStore.Audio.Media.ALBUM,
            MediaStore.Audio.Media.ALBUM_ID, MediaStore.Audio.Media.ALBUM_ARTIST, MediaStore.Audio.Media.TRACK,
            MediaStore.Audio.Media.DURATION, MediaStore.Audio.Media.YEAR, MediaStore.Audio.Media.BITRATE,
        )
        if (Build.VERSION.SDK_INT >= 34) {
            columns += MediaStore.Audio.Media.SAMPLERATE
            columns += MediaStore.Audio.Media.BITS_PER_SAMPLE
        }
        val args = Bundle().apply {
            putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.Audio.Media.IS_MUSIC} != 0")
        }
        val uri = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        // DISC_NUMBER where the provider has the column (a query asking for a column it lacks fails).
        return try {
            rows(uri, columns + MediaStore.Audio.Media.DISC_NUMBER, args, true)
        } catch (e: IllegalArgumentException) {
            rows(uri, columns, args, false)
        }
    }

    private fun rows(uri: Uri, columns: List<String>, args: Bundle, disc: Boolean): ByteArray {
        val out = StringBuilder()
        try {
            app.contentResolver.query(uri, columns.toTypedArray(), args, null)?.use { cur ->
                val col = { name: String -> cur.getColumnIndex(name) }
                val text = { i: Int -> if (i < 0 || cur.isNull(i)) "" else clean(cur.getString(i)) }
                val id = col(MediaStore.Audio.Media._ID)
                val relative = col(MediaStore.Audio.Media.RELATIVE_PATH)
                val name = col(MediaStore.Audio.Media.DISPLAY_NAME)
                val mime = col(MediaStore.Audio.Media.MIME_TYPE)
                val size = col(MediaStore.Audio.Media.SIZE)
                val added = col(MediaStore.Audio.Media.DATE_ADDED)
                val title = col(MediaStore.Audio.Media.TITLE)
                val artist = col(MediaStore.Audio.Media.ARTIST)
                val album = col(MediaStore.Audio.Media.ALBUM)
                val albumId = col(MediaStore.Audio.Media.ALBUM_ID)
                val albumArtist = col(MediaStore.Audio.Media.ALBUM_ARTIST)
                val track = col(MediaStore.Audio.Media.TRACK)
                val discNumber = if (disc) col(MediaStore.Audio.Media.DISC_NUMBER) else -1
                val duration = col(MediaStore.Audio.Media.DURATION)
                val year = col(MediaStore.Audio.Media.YEAR)
                val rate = if (Build.VERSION.SDK_INT >= 34) col(MediaStore.Audio.Media.SAMPLERATE) else -1
                val bits = if (Build.VERSION.SDK_INT >= 34) col(MediaStore.Audio.Media.BITS_PER_SAMPLE) else -1
                val bitrate = col(MediaStore.Audio.Media.BITRATE)
                while (cur.moveToNext()) {
                    val rowId = cur.getLong(id)
                    val fileName = text(name)
                    out.append(rowId).append('\t')
                        .append(ContentUris.withAppendedId(uri, rowId)).append('\t')
                        .append(text(relative)).append(fileName).append('\t')
                        .append(fileName).append('\t')
                        .append(text(mime)).append('\t')
                        .append(text(size)).append('\t')
                        .append(if (added < 0 || cur.isNull(added)) "" else (cur.getLong(added) * 1000).toString()).append('\t')
                        .append(text(title)).append('\t')
                        .append(text(artist)).append('\t')
                        .append(text(album)).append('\t')
                        .append(text(albumId)).append('\t')
                        .append(text(albumArtist)).append('\t')
                        .append(text(track)).append('\t')
                        .append(text(discNumber)).append('\t')
                        .append(text(duration)).append('\t')
                        .append(text(year)).append('\t')
                        .append(text(rate)).append('\t')
                        .append(text(bits)).append('\t')
                        .append(text(bitrate)).append('\n')
                }
            }
        } catch (e: SecurityException) {
            // No permission: no rows.
        }
        return out.toString().toByteArray()
    }

    /**
     * The music's absolute paths (MediaStore DATA), a row each: id, a tab, the path. Another device's Tını names this
     * phone's tracks by them (as Konrul's media.list gives them); the library's own paths are volume-relative.
     */
    @Suppress("DEPRECATION")
    fun audioPaths(): ByteArray {
        val out = StringBuilder()
        val columns = arrayOf(MediaStore.Audio.Media._ID, MediaStore.Audio.Media.DATA)
        val args = Bundle().apply {
            putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.Audio.Media.IS_MUSIC} != 0")
        }
        try {
            app.contentResolver.query(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, columns, args, null)?.use { cur ->
                while (cur.moveToNext()) {
                    if (cur.isNull(1)) continue
                    out.append(cur.getLong(0)).append('\t').append(clean(cur.getString(1))).append('\n')
                }
            }
        } catch (e: SecurityException) {
            // No permission: no rows.
        }
        return out.toString().toByteArray()
    }

    /** An album's cover (the system's thumbnail of the album, else of the track) written as a JPEG at `out`. */
    fun cover(albumId: Long, trackUri: ByteArray, size: Int, out: ByteArray): Boolean {
        val resolver = app.contentResolver
        val wanted = Size(size, size)
        val bitmap = try {
            resolver.loadThumbnail(ContentUris.withAppendedId(MediaStore.Audio.Albums.EXTERNAL_CONTENT_URI, albumId), wanted, null)
        } catch (e: Exception) {
            try {
                resolver.loadThumbnail(Uri.parse(String(trackUri)), wanted, null)
            } catch (e: Exception) {
                return false
            }
        }
        return try {
            File(String(out)).outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 90, it) }
        } catch (e: Exception) {
            false
        } finally {
            bitmap.recycle()
        }
    }

    /** The authority of Konrul's provider that answered last (the debug build's when the release one is absent). */
    @Volatile private var konrulAuthority = "com.plyg.airlink.api"

    /**
     * One line of Konrul's API 5 and its answer line; empty when Konrul is absent or throws. Blocks up to 25 s:
     * called from a worker, never the UI thread.
     */
    fun konrulCall(line: ByteArray): ByteArray {
        val authorities = listOf(konrulAuthority, "com.plyg.airlink.api", "com.plyg.airlink.debug.api").distinct()
        for (authority in authorities) {
            try {
                val back = app.contentResolver.call(Uri.parse("content://$authority"), "request", String(line), null)
                konrulAuthority = authority
                return back?.getString("response")?.toByteArray() ?: ByteArray(0)
            } catch (e: IllegalArgumentException) {
                // (no such provider: the next authority)
            } catch (e: SecurityException) {
                // (Konrul is there, and hasn't granted AIRLINK_API: not the same as Konrul missing)
                return """{"id":null,"error":{"code":"not_allowed"}}""".toByteArray()
            } catch (e: Exception) {
                return ByteArray(0)
            }
        }
        return ByteArray(0)
    }

    // ---- sending: Konrul's SEND_TO_DEVICE (contract §1), and what its fling asks of this app (§3) ----

    private const val SEND_REQUEST = 105

    /** The package of the Konrul that answered (its debug build when only that one is installed). */
    private val konrulPackage get() = if (konrulAuthority.contains("debug")) "com.plyg.airlink.debug" else "com.plyg.airlink"

    /**
     * Sends the tracks (their `content://` uris, a line each) to a device through Konrul; empty `device`: Konrul's
     * fling target. Konrul copies them while it holds the read grant. The answer comes to [activityResult].
     */
    fun sendToDevice(uris: ByteArray, device: ByteArray) {
        val list = String(uris).split('\n').filter { it.isNotEmpty() }.map { Uri.parse(it) }
        if (list.isEmpty()) return
        val intent = Intent("com.plyg.airlink.action.SEND_TO_DEVICE")
            .setPackage(konrulPackage)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        if (list.size == 1) intent.putExtra(Intent.EXTRA_STREAM, list[0])
        else intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(list))
        val clip = android.content.ClipData.newRawUri(null, list[0])
        list.drop(1).forEach { clip.addItem(android.content.ClipData.Item(it)) }
        intent.clipData = clip
        val id = String(device)
        if (id.isNotEmpty()) intent.putExtra("com.plyg.airlink.extra.DEVICE_ID", id)
        activity.runOnUiThread {
            try {
                @Suppress("DEPRECATION") activity.startActivityForResult(intent, SEND_REQUEST)
            } catch (e: Exception) {
                nativeSent(ByteArray(0), "no_device".toByteArray())
            }
        }
    }

    /** Konrul's answer to a send (the transfer's id, or the error's code); the user's answer to a consent dialog. */
    fun activityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == CONSENT_REQUEST) {
            nativeConsent(resultCode == Activity.RESULT_OK)
            return
        }
        if (requestCode == TAGS_CONSENT_REQUEST) {
            tagsConsentShown = false
            android.util.Log.i("tini", "tags consent: result $resultCode")
            nativeTagsConsent(resultCode == Activity.RESULT_OK)
            return
        }
        if (requestCode == PICK_IMAGE_REQUEST) {
            picked(if (resultCode == Activity.RESULT_OK) data?.data else null)
            return
        }
        if (requestCode != SEND_REQUEST) return
        val id = if (resultCode == Activity.RESULT_OK) data?.getStringExtra("com.plyg.airlink.extra.TRANSFER_ID") else null
        val error = if (resultCode == Activity.RESULT_OK) null else data?.getStringExtra("com.plyg.airlink.extra.ERROR")
        nativeSent((id ?: "").toByteArray(), (error ?: "").toByteArray())
    }

    // ---- playlists: the .m3u / .m3u8 files of Music/Playlists, through MediaStore's playlist collection ----
    // (its uris are what Rust passes back: they open for reading, and createWriteRequest / createTrashRequest take
    // them, which they don't the Files collection's; a row there has the same _id as in Files)

    private const val CONSENT_REQUEST = 7302
    private const val PLAYLIST_DIR = "Music/Playlists/"

    private val filesUri: Uri get() = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
    @Suppress("DEPRECATION")
    private val playlistsUri: Uri get() = MediaStore.Audio.Playlists.getContentUri(MediaStore.VOLUME_EXTERNAL)

    private fun ok(uri: Uri): ByteArray = "ok\t$uri".toByteArray()
    private val consent get() = "consent".toByteArray()
    private val failed get() = "failed".toByteArray()

    /**
     * The playlist files, a row each: `uri\tname\town` (own: `1` when Tını made it, else `0`). Trashed and pending
     * files are left out (MediaStore's default).
     */
    fun playlists(): ByteArray {
        val out = StringBuilder()
        val columns = arrayOf(
            MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.OWNER_PACKAGE_NAME,
        )
        val name = MediaStore.MediaColumns.DISPLAY_NAME
        val args = Bundle().apply {
            putString(
                ContentResolver.QUERY_ARG_SQL_SELECTION,
                "lower(${MediaStore.MediaColumns.RELATIVE_PATH}) = ? AND " +
                    "(lower($name) LIKE '%.m3u' OR lower($name) LIKE '%.m3u8')",
            )
            putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(PLAYLIST_DIR.lowercase()))
        }
        try {
            app.contentResolver.query(playlistsUri, columns, args, null)?.use { cur ->
                val id = cur.getColumnIndexOrThrow(MediaStore.MediaColumns._ID)
                val display = cur.getColumnIndexOrThrow(name)
                val owner = cur.getColumnIndexOrThrow(MediaStore.MediaColumns.OWNER_PACKAGE_NAME)
                while (cur.moveToNext()) {
                    val file = if (cur.isNull(display)) "" else cur.getString(display)
                    if (file.isEmpty()) continue
                    val own = !cur.isNull(owner) && cur.getString(owner) == app.packageName
                    out.append(ContentUris.withAppendedId(playlistsUri, cur.getLong(id))).append('\t')
                        .append(clean(file)).append('\t')
                        .append(if (own) '1' else '0').append('\n')
                }
            }
        } catch (e: Exception) {
            // (no permission, or the provider refused: no lists)
        }
        return out.toString().toByteArray()
    }

    /** The file's bytes; empty when it can't be read. */
    fun readPlaylist(uri: ByteArray): ByteArray = try {
        app.contentResolver.openInputStream(Uri.parse(String(uri)))?.use { it.readBytes() } ?: ByteArray(0)
    } catch (e: Exception) {
        ByteArray(0)
    }

    /**
     * Writes `text` into the file `uri`, or (empty `uri`) into a new file `name` in Music/Playlists. Answers
     * `ok\t<uri>`, `consent` (another app's file: [askConsent]), or `failed`.
     */
    fun writePlaylist(uri: ByteArray, name: ByteArray, text: ByteArray): ByteArray {
        val resolver = app.contentResolver
        if (uri.isEmpty()) {
            val values = ContentValues().apply {
                put(MediaStore.Files.FileColumns.DISPLAY_NAME, String(name))
                put(MediaStore.Files.FileColumns.RELATIVE_PATH, PLAYLIST_DIR)
                put(MediaStore.Files.FileColumns.MIME_TYPE, "audio/x-mpegurl")
                put(MediaStore.Files.FileColumns.IS_PENDING, 1)
            }
            val made = try {
                resolver.insert(filesUri, values)
            } catch (e: Exception) {
                null
            } ?: return failed
            return try {
                val out = resolver.openOutputStream(made, "w") ?: throw java.io.IOException("no stream")
                out.use { it.write(text) }
                val done = ContentValues().apply { put(MediaStore.Files.FileColumns.IS_PENDING, 0) }
                if (resolver.update(made, done, null, null) == 0) throw java.io.IOException("not published")
                // (made in Files, where a new file can be; answered as the playlist collection's, as playlists() lists it)
                ok(ContentUris.withAppendedId(playlistsUri, ContentUris.parseId(made)))
            } catch (e: Exception) {
                // (the half-made file of this app's own insert goes)
                try { resolver.delete(made, null, null) } catch (e: Exception) {}
                failed
            }
        }
        val target = Uri.parse(String(uri))
        return try {
            val out = resolver.openOutputStream(target, "wt") ?: return failed
            out.use { it.write(text) }
            ok(target)
        } catch (e: SecurityException) {
            // (another app's file: a RecoverableSecurityException, the user can let Tını)
            consent
        } catch (e: Exception) {
            failed
        }
    }

    /** Renames the file to `name` (its whole new file name); answers as [writePlaylist]. */
    fun renamePlaylist(uri: ByteArray, name: ByteArray): ByteArray {
        val target = Uri.parse(String(uri))
        // (with the type: given only the name, MediaStore appends `.m3u` to a `.m3u8` one, the type's first extension)
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, String(name))
            put(MediaStore.MediaColumns.MIME_TYPE, "audio/x-mpegurl")
        }
        return update(target, values)
    }

    /** Moves the file to the trash (never a hard delete); answers as [writePlaylist]. */
    fun trashPlaylist(uri: ByteArray): ByteArray {
        val target = Uri.parse(String(uri))
        val values = ContentValues().apply { put(MediaStore.Files.FileColumns.IS_TRASHED, 1) }
        return update(target, values)
    }

    private fun update(target: Uri, values: ContentValues): ByteArray = try {
        if (app.contentResolver.update(target, values, null, null) > 0) ok(target) else failed
    } catch (e: SecurityException) {
        // (as writePlaylist's)
        consent
    } catch (e: Exception) {
        failed
    }

    /**
     * The system's dialog asking the user to let Tını change (or `trash`) another app's file; the answer comes to
     * [activityResult] and on as `nativeConsent`.
     */
    fun askConsent(uri: ByteArray, trash: Boolean) {
        val target = Uri.parse(String(uri))
        activity.runOnUiThread {
            try {
                val resolver = app.contentResolver
                val request = if (trash) MediaStore.createTrashRequest(resolver, listOf(target), true)
                    else MediaStore.createWriteRequest(resolver, listOf(target))
                @Suppress("DEPRECATION")
                activity.startIntentSenderForResult(request.intentSender, CONSENT_REQUEST, null, 0, 0, 0)
            } catch (e: Exception) {
                nativeConsent(false)
            }
        }
    }

    // ---- a playlist's picture: Tını's own JPEGs in Pictures/Tını/Listeler, through MediaStore's Images ----
    // (paths are library-relative, `Pictures/Tını/Listeler/Yol.jpg`; with READ_MEDIA_AUDIO only, Tını sees and
    // writes the rows it made, so another app's picture is one it can't read)

    private const val PICK_IMAGE_REQUEST = 7303

    /** The longest side the picture being picked is scaled to (a playlist's 1024, a track's cover 1000). */
    @Volatile private var pickSide = 1024

    private val imagesUri: Uri get() = MediaStore.Images.Media.EXTERNAL_CONTENT_URI

    /** A path's folder as MediaStore keeps it (`Pictures/Tını/Listeler/`) and its file name. */
    private fun splitPath(path: String): Pair<String, String> {
        val cut = path.lastIndexOf('/')
        return if (cut < 0) Pair("", path) else Pair(path.substring(0, cut + 1), path.substring(cut + 1))
    }

    /** The Images row at `path` that Tını can see (its own), or none. */
    private fun imageRow(path: String): Uri? {
        val (dir, name) = splitPath(path)
        if (name.isEmpty()) return null
        val args = Bundle().apply {
            putString(
                ContentResolver.QUERY_ARG_SQL_SELECTION,
                "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
            )
            putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(dir, name))
        }
        return try {
            app.contentResolver.query(imagesUri, arrayOf(MediaStore.MediaColumns._ID), args, null)?.use { cur ->
                if (cur.moveToFirst()) ContentUris.withAppendedId(imagesUri, cur.getLong(0)) else null
            }
        } catch (e: Exception) {
            null
        }
    }

    /** The row's file name and folder now (MediaStore may have changed the name it was given), or none. */
    private fun imagePath(row: Uri): String? = try {
        val columns = arrayOf(MediaStore.MediaColumns.RELATIVE_PATH, MediaStore.MediaColumns.DISPLAY_NAME)
        // (its own pending row too: a picture just made is pending until written)
        val args = Bundle().apply { putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_INCLUDE) }
        app.contentResolver.query(row, columns, args, null)?.use { cur ->
            if (cur.moveToFirst() && !cur.isNull(0) && !cur.isNull(1)) cur.getString(0) + cur.getString(1) else null
        }
    } catch (e: Exception) {
        null
    }

    /** The picture's bytes; empty when there is none Tını can read. */
    fun readImage(path: ByteArray): ByteArray {
        val row = imageRow(String(path)) ?: return ByteArray(0)
        return try {
            app.contentResolver.openInputStream(row)?.use { it.readBytes() } ?: ByteArray(0)
        } catch (e: Exception) {
            ByteArray(0)
        }
    }

    /** Creates or overwrites Tını's picture at `path`; answers `ok\t<uri>`, `consent` or `failed`. */
    fun saveImage(path: ByteArray, jpeg: ByteArray): ByteArray {
        val wanted = String(path)
        val resolver = app.contentResolver
        imageRow(wanted)?.let { row ->
            return try {
                val out = resolver.openOutputStream(row, "wt") ?: return failed
                out.use { it.write(jpeg) }
                ok(row)
            } catch (e: SecurityException) {
                consent
            } catch (e: Exception) {
                failed
            }
        }
        val (dir, name) = splitPath(wanted)
        if (name.isEmpty()) return failed
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.RELATIVE_PATH, dir)
            put(MediaStore.MediaColumns.MIME_TYPE, "image/jpeg")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val made = try {
            resolver.insert(imagesUri, values)
        } catch (e: Exception) {
            null
        } ?: return failed
        return try {
            // (a file of that name Tını can't see, another app's: MediaStore names this one `Yol (1).jpg`, not ours)
            if (imagePath(made) != wanted) throw java.io.IOException("named otherwise")
            val out = resolver.openOutputStream(made, "w") ?: throw java.io.IOException("no stream")
            out.use { it.write(jpeg) }
            val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
            if (resolver.update(made, done, null, null) == 0) throw java.io.IOException("not published")
            ok(made)
        } catch (e: Exception) {
            try { resolver.delete(made, null, null) } catch (e: Exception) {}
            failed
        }
    }

    /** Renames (or moves) Tını's picture `from` to `to`; answers as [saveImage]. */
    fun renameImage(from: ByteArray, to: ByteArray): ByteArray {
        val wanted = String(to)
        val row = imageRow(String(from)) ?: return failed
        val (dir, name) = splitPath(wanted)
        if (name.isEmpty()) return failed
        // (with the type, as renamePlaylist's: MediaStore keeps the extension then)
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.RELATIVE_PATH, dir)
            put(MediaStore.MediaColumns.MIME_TYPE, "image/jpeg")
        }
        val answer = update(row, values)
        if (String(answer).startsWith("ok\t") && imagePath(row) != wanted) {
            // (renamed otherwise, a name taken: put back)
            val back = splitPath(String(from))
            val undo = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, back.second)
                put(MediaStore.MediaColumns.RELATIVE_PATH, back.first)
                put(MediaStore.MediaColumns.MIME_TYPE, "image/jpeg")
            }
            update(row, undo)
            return failed
        }
        return answer
    }

    /** Moves Tını's picture to the trash; answers as [saveImage]. */
    fun trashImage(path: ByteArray): ByteArray {
        val row = imageRow(String(path)) ?: return failed
        val values = ContentValues().apply { put(MediaStore.MediaColumns.IS_TRASHED, 1) }
        return update(row, values)
    }

    /**
     * The system's photo picker (no permission needed), the picture to be scaled so its longest side is at most
     * `maxPx`; its answer comes to [activityResult], on as `nativePicked`.
     */
    fun pickImage(maxPx: Int) {
        pickSide = maxOf(1, maxPx)
        val photoPicker = Build.VERSION.SDK_INT >= 33 || SdkExtensions.getExtensionVersion(Build.VERSION_CODES.R) >= 2
        val intent = if (photoPicker) Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*")
            else Intent(Intent.ACTION_GET_CONTENT).setType("image/*").addCategory(Intent.CATEGORY_OPENABLE)
        activity.runOnUiThread {
            try {
                @Suppress("DEPRECATION") activity.startActivityForResult(intent, PICK_IMAGE_REQUEST)
            } catch (e: Exception) {
                nativePicked(ByteArray(0), true)
            }
        }
    }

    /**
     * The picked picture decoded, scaled so its longest side is at most [pickSide] px, as a JPEG (quality 90) to
     * `nativePicked` on the main thread; empty for a cancel, empty and failed for a picture that can't be read.
     */
    private fun picked(uri: Uri?) {
        if (uri == null) {
            nativePicked(ByteArray(0), false)
            return
        }
        val resolver = app.contentResolver
        val main = Handler(Looper.getMainLooper())
        val side = pickSide
        Thread {
            val jpeg = try {
                val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { decoder, info, _ ->
                    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                    val w = info.size.width
                    val h = info.size.height
                    val longest = maxOf(w, h)
                    if (longest > side) {
                        val scale = side.toDouble() / longest
                        decoder.setTargetSize(maxOf(1, (w * scale).toInt()), maxOf(1, (h * scale).toInt()))
                    }
                }
                // (JPEG has no transparency: a transparent picture is laid on white, else its clear parts turn black)
                val opaque = if (bitmap.hasAlpha()) onWhite(bitmap) else bitmap
                try {
                    val out = ByteArrayOutputStream()
                    if (opaque.compress(Bitmap.CompressFormat.JPEG, 90, out)) out.toByteArray() else ByteArray(0)
                } finally {
                    if (opaque !== bitmap) opaque.recycle()
                    bitmap.recycle()
                }
            } catch (e: Exception) {
                ByteArray(0)
            } catch (e: OutOfMemoryError) {
                ByteArray(0)
            }
            main.post { nativePicked(jpeg, jpeg.isEmpty()) }
        }.start()
    }

    /** `bitmap` drawn over white, as a new bitmap of its size. */
    private fun onWhite(bitmap: Bitmap): Bitmap {
        val white = Bitmap.createBitmap(bitmap.width, bitmap.height, Bitmap.Config.ARGB_8888)
        val canvas = android.graphics.Canvas(white)
        canvas.drawColor(android.graphics.Color.WHITE)
        canvas.drawBitmap(bitmap, 0f, 0f, null)
        return white
    }

    // ---- a track's tags: its file opened by its library uri (content://media/external/audio/media/<id>) ----

    private const val TAGS_CONSENT_REQUEST = 7304

    /**
     * The track's file opened to read its tags, or (`write`) to read and write them, as a descriptor now Rust's
     * (it closes it); -1 when it can't be opened (gone, or another app's file without the user's consent).
     */
    fun openTrack(uri: ByteArray, write: Boolean): Int = try {
        app.contentResolver.openFileDescriptor(Uri.parse(String(uri)), if (write) "rw" else "r")?.detachFd() ?: -1
    } catch (e: Exception) {
        -1
    }

    /** The uris of a line each. */
    private fun uriLines(rows: ByteArray): List<Uri> = String(rows).split('\n').filter { it.isNotEmpty() }.map { Uri.parse(it) }

    /** A consent dialog for tags shown and not answered yet (main thread). */
    private var tagsConsentShown = false

    /**
     * The ids (of the audio collection) of the tracks whose files Tını made (their rows' owner): it changes them
     * without asking. One query for a few hundred at a time; a uri that isn't an audio row's, or a query refused,
     * counts as another app's file.
     */
    private fun ownTracks(uris: List<Uri>): Set<Long> {
        val ids = uris.mapNotNull { try { ContentUris.parseId(it).takeIf { id -> id >= 0 } } catch (e: Exception) { null } }
        val own = HashSet<Long>()
        val base = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        val columns = arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.OWNER_PACKAGE_NAME)
        for (chunk in ids.distinct().chunked(500)) {
            val args = Bundle().apply {
                putString(
                    ContentResolver.QUERY_ARG_SQL_SELECTION,
                    "${MediaStore.MediaColumns._ID} IN (${chunk.joinToString(",") { "?" }})",
                )
                putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, chunk.map { it.toString() }.toTypedArray())
            }
            try {
                app.contentResolver.query(base, columns, args, null)?.use { cur ->
                    while (cur.moveToNext()) {
                        if (!cur.isNull(1) && cur.getString(1) == app.packageName) own += cur.getLong(0)
                    }
                }
            } catch (e: Exception) {
                // (refused: these count as others' files)
            }
        }
        return own
    }

    /**
     * The user's consent, one dialog for them all, to change the files of these tracks (a uri a line); Tını's own
     * need none, so with only those the answer is yes at once. Their owners are read on a thread of its own; the
     * dialog and the answer (`nativeTagsConsent`, the dialog's through [activityResult]) are on the main thread.
     */
    fun askTagsConsent(uris: ByteArray) {
        val all = uriLines(uris)
        val main = Handler(Looper.getMainLooper())
        Thread {
            val own = ownTracks(all)
            val others = all.filterNot { uri ->
                try { ContentUris.parseId(uri) in own } catch (e: Exception) { false }
            }
            main.post {
                if (others.isEmpty()) {
                    nativeTagsConsent(true)
                    return@post
                }
                try {
                    val request = MediaStore.createWriteRequest(app.contentResolver, others)
                    @Suppress("DEPRECATION")
                    activity.startIntentSenderForResult(request.intentSender, TAGS_CONSENT_REQUEST, null, 0, 0, 0)
                    tagsConsentShown = true
                } catch (e: Exception) {
                    // (the class only: the message may name a file)
                    android.util.Log.i("tini", "tags consent: ${e.javaClass.simpleName}")
                    nativeTagsConsentFailed()
                }
            }
        }.start()
    }

    /**
     * The activity is going for good (finishing: not made again, so a dialog's result never comes to it): a tags
     * consent still shown is let go silently, so later saves aren't kept waiting for it.
     */
    fun destroyed(finishing: Boolean) {
        if (finishing && tagsConsentShown) {
            tagsConsentShown = false
            nativeTagsConsentLost()
        }
    }

    /** Tells the media scanner these tracks' files changed (a uri a line); the audio observer then reloads. */
    fun rescan(uris: ByteArray) {
        val paths = uriLines(uris).mapNotNull { uri ->
            try {
                @Suppress("DEPRECATION")
                app.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns.DATA), null, null)?.use { cur ->
                    if (cur.moveToFirst() && !cur.isNull(0)) cur.getString(0) else null
                }
            } catch (e: Exception) {
                null
            }
        }.filter { it.isNotEmpty() }
        val asked = uriLines(uris).size
        if (paths.size < asked) android.util.Log.i("tini", "tags: ${asked - paths.size} of $asked files not found to rescan")
        if (paths.isEmpty()) return
        MediaScannerConnection.scanFile(app, paths.toTypedArray(), null, null)
    }

    /** What Konrul's fling reads (KonrulShownProvider): `uri\tmime\tname` of the playing local track, empty for none. */
    @Volatile var shown: String = ""
        private set

    fun setShown(row: ByteArray) {
        shown = String(row)
    }

    /** The phone's public Music/Tını folder, made if missing (where downloads go). */
    fun musicDir(): ByteArray {
        val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), "Tını")
        dir.mkdirs()
        return dir.absolutePath.toByteArray()
    }

    /** Tells the media scanner about files (their paths, a line each) so they show up in the library. */
    fun scanFiles(rows: ByteArray) {
        val paths = String(rows).split('\n').filter { it.isNotEmpty() }
        if (paths.isEmpty()) return
        MediaScannerConnection.scanFile(app, paths.toTypedArray(), null, null)
    }

    /** The app's cache folder. */
    fun cacheDir(): ByteArray = app.cacheDir.absolutePath.toByteArray()

    /** The app's own lasting files (the settings). */
    fun filesDir(): ByteArray = app.filesDir.absolutePath.toByteArray()

    // ---- playing for another device's Tını: Konrul's message, and the foreground service while it plays ----

    /**
     * A message from another device's Tını that Konrul brought by its broadcast ([AppMessageReceiver]): `device` (the
     * sender's Konrul id), `sender` (the sender's app) and `body` (JSON text) handed to Rust as an `apps.message` event.
     * After [start], on the main thread.
     */
    fun message(device: String, sender: String, body: String) {
        if (!::app.isInitialized) return
        nativeMessage(device.toByteArray(), sender.toByteArray(), body.toByteArray())
    }

    /** Whether Rust plays for a controller now: [PlaybackService] stays while it does. */
    @Volatile var serving = false
        private set

    /**
     * Rust plays for a controller (`on`), or no longer: the foreground service started, or stopped once it is in the
     * foreground. Android may refuse Tını the start while it is in the background (logged; the music plays on as long
     * as Android lets the process be; Konrul's own start of the service is the one it allows). From any thread.
     */
    fun serve(on: Boolean) {
        serving = on
        if (!::app.isInitialized) return
        // (on the main thread, in order: a stop never overtakes the start before it)
        main.post {
            main.removeCallbacks(linger)
            if (on) {
                PlaybackService.started()
                startPlayback(app)
            } else if (!serving) {
                // (kept a while: a controller coming back soon finds it in the foreground, which Tını in the
                // background couldn't start again, and Android mutes what plays without it)
                PlaybackService.keep()
                main.postDelayed(linger, LINGER_MS)
            }
        }
    }

    private val main by lazy { Handler(Looper.getMainLooper()) }

    /** The service stopped, the controllers gone for [LINGER_MS]. */
    private val linger = Runnable { if (!serving) PlaybackService.stop() }

    /** How long the service stays after the last controller left. */
    private const val LINGER_MS = 10 * 60 * 1000L

    /** The foreground service started, if Android lets Tını start it now (its refusal logged, by its class only). */
    private fun startPlayback(context: Context) {
        try {
            context.startForegroundService(Intent(context, PlaybackService::class.java))
        } catch (e: Exception) {
            android.util.Log.i("tini", "remote: the playback service didn't start (${e.javaClass.simpleName})")
        }
    }

    @JvmStatic private external fun nativeInit(bridge: TiniBridge)
    @JvmStatic private external fun nativeLibraryChanged()
    @JvmStatic private external fun nativeSent(transferId: ByteArray, error: ByteArray)
    @JvmStatic private external fun nativeConsent(granted: Boolean)
    @JvmStatic private external fun nativePicked(jpeg: ByteArray, failed: Boolean)
    @JvmStatic private external fun nativeTagsConsent(granted: Boolean)
    @JvmStatic private external fun nativeTagsConsentLost()
    @JvmStatic private external fun nativeTagsConsentFailed()
    @JvmStatic private external fun nativeInFront(front: Boolean)
    @JvmStatic private external fun nativeAnswered(id: Long, device: ByteArray, allow: Boolean)
    @JvmStatic private external fun nativeMessage(device: ByteArray, app: ByteArray, body: ByteArray)
}
