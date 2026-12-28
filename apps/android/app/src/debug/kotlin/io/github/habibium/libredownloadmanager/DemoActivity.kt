package io.github.habibium.libredownloadmanager

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import io.github.habibium.libredownloadmanager.engine.AddRequest

/**
 * Shows the app with made-up downloads, see [DemoEngine]. Needs a fresh process: `adb shell am force-stop`. With `link` and
 * `seconds`, it plans a real download instead, to see whether the system wakes the app.
 */
class DemoActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val link = intent.getStringExtra("link")
        if (link != null) {
            val start = (System.currentTimeMillis() / 1000 + (intent.getStringExtra("seconds")?.toLong() ?: 60)).toULong()
            App.of(this).downloads.launch { add(AddRequest(link, startAt = start)) }
            startActivity(Intent(this, MainActivity::class.java))
            return finish()
        }
        val scene = intent.getStringExtra("scene") ?: "mixed"
        App.of(this).downloads.fetchesVideos = true
        App.of(this).downloads.opener = { listener -> DemoEngine(scene, listener) }
        startActivity(Intent(this, MainActivity::class.java))
        finish()
    }
}
