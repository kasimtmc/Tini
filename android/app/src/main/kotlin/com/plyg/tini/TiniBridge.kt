package com.plyg.tini

import android.Manifest
import android.app.Activity
import android.content.ContentResolver
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.graphics.Bitmap
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.provider.Settings
import android.util.Size
import java.io.File

/**
 * What the Rust side (app/src/platform/android.rs) calls for Android's music: the library's rows, the permission,
 * covers, the app's folders. Text crosses as UTF-8 byte arrays (KompozR's way). The natives are
 * `Java_com_plyg_tini_TiniBridge_*` exports of libtini.so.
 */
object TiniBridge {
    private lateinit var activity: Activity
    private var observer: ContentObserver? = null

    fun init(activity: Activity) {
        this.activity = activity
        nativeInit(this)
        observer?.let { activity.contentResolver.unregisterContentObserver(it) }
        val o = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                // (Rust waits for the rest of a burst before reading again)
                nativeLibraryChanged()
            }
        }
        activity.contentResolver.registerContentObserver(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, true, o)
        observer = o
    }

    /** Back in front: the library read again (what changed while away, a permission changed in the settings). */
    fun resumed() {
        if (!::activity.isInitialized) return
        nativeLibraryChanged()
    }

    fun permissionsResult() {
        nativeLibraryChanged()
    }

    // ---- the permission: 0 not asked (or asked and refused once), 1 granted, 2 refused for good ----

    private val audioPermission: String
        get() = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO
            else Manifest.permission.READ_EXTERNAL_STORAGE

    private val prefs get() = activity.getSharedPreferences("tini", Context.MODE_PRIVATE)

    fun permissionState(): Int {
        if (activity.checkSelfPermission(audioPermission) == PackageManager.PERMISSION_GRANTED) return 1
        // Asked before and Android no longer explains why (refused twice, or "don't ask again"): its settings only.
        if (prefs.getBoolean("asked", false) && !activity.shouldShowRequestPermissionRationale(audioPermission)) return 2
        return 0
    }

    fun requestPermission() {
        prefs.edit().putBoolean("asked", true).apply()
        activity.runOnUiThread { activity.requestPermissions(arrayOf(audioPermission), 1) }
    }

    fun openAppSettings() {
        val settings = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))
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
            activity.contentResolver.query(uri, columns.toTypedArray(), args, null)?.use { cur ->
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

    /** An album's cover (the system's thumbnail of the album, else of the track) written as a JPEG at `out`. */
    fun cover(albumId: Long, trackUri: ByteArray, size: Int, out: ByteArray): Boolean {
        val resolver = activity.contentResolver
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
                val back = activity.contentResolver.call(Uri.parse("content://$authority"), "request", String(line), null)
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
        MediaScannerConnection.scanFile(activity, paths.toTypedArray(), null, null)
    }

    /** The app's cache folder. */
    fun cacheDir(): ByteArray = activity.cacheDir.absolutePath.toByteArray()

    /** The app's own lasting files (the settings). */
    fun filesDir(): ByteArray = activity.filesDir.absolutePath.toByteArray()

    @JvmStatic private external fun nativeInit(bridge: TiniBridge)
    @JvmStatic private external fun nativeLibraryChanged()
}
