package com.plyg.tini

import android.app.Activity

/**
 * What the Rust side (app/src/platform/android.rs) calls for Android's music: the library's rows, the permission,
 * covers, the app's folders. Text crosses as UTF-8 byte arrays (KompozR's way). The natives are
 * `Java_com_plyg_tini_TiniBridge_*` exports of libtini.so.
 *
 * The library, the permission and the covers are stubs for now (no music, no permission); they are filled in with
 * MediaStore's audio later.
 */
object TiniBridge {
    private lateinit var activity: Activity

    fun init(activity: Activity) {
        this.activity = activity
        nativeInit(this)
    }

    /** Back in front: the library read again (what changed while away, a permission changed in the settings). */
    fun resumed() {
        if (!::activity.isInitialized) return
        nativeLibraryChanged()
    }

    fun permissionsResult() {
        nativeLibraryChanged()
    }

    /** The audio rows (tini-library's `tracks_from_rows` reads them); none yet. */
    fun queryAudio(): ByteArray = ByteArray(0)

    /** The permission: 0 not asked, 1 granted, 2 denied; not asked yet. */
    fun permissionState(): Int = 0

    fun requestPermission() {}

    fun openAppSettings() {}

    /** An album's cover written as a JPEG at `out`, `size` pixels at most; none yet. */
    @Suppress("UNUSED_PARAMETER")
    fun cover(albumId: Long, trackUri: ByteArray, size: Int, out: ByteArray): Boolean = false

    /** The app's cache folder. */
    fun cacheDir(): ByteArray = activity.cacheDir.absolutePath.toByteArray()

    /** The app's own lasting files (the settings). */
    fun filesDir(): ByteArray = activity.filesDir.absolutePath.toByteArray()

    @JvmStatic private external fun nativeInit(bridge: TiniBridge)
    @JvmStatic private external fun nativeLibraryChanged()
}
