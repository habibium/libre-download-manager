package io.github.habibium.libredownloadmanager

import android.app.Activity
import android.content.Intent
import android.os.Bundle

/** Shows the app with made-up downloads, see [DemoEngine]. Needs a fresh process: `adb shell am force-stop`. */
class DemoActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val scene = intent.getStringExtra("scene") ?: "mixed"
        App.of(this).downloads.opener = { listener -> DemoEngine(DemoEngine.scene(scene), listener) }
        startActivity(Intent(this, MainActivity::class.java))
        finish()
    }
}
