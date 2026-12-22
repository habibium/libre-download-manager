package io.github.habibium.libredownloadmanager

import android.app.Activity
import android.os.Bundle
import android.widget.Toast

/** Opens a finished download from its notification. Shows nothing itself. */
class OpenFileActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val problem = intent.getStringExtra(PATH)?.let { SharedFiles.open(this, it) }
        if (problem != null) Toast.makeText(this, problem, Toast.LENGTH_LONG).show()
        finish()
    }

    companion object {
        const val PATH = "path"
    }
}
