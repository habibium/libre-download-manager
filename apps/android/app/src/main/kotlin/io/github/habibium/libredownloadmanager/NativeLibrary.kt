package io.github.habibium.libredownloadmanager

import android.content.Context

/** The parts of the engine's library that are not covered by the generated bindings. */
object NativeLibrary {
    init {
        System.loadLibrary("ldm_ffi")
    }

    /** Must run before the engine is opened, because the system checks the certificates. */
    external fun init(context: Context)
}
