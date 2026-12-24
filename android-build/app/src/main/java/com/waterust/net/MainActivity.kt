package com.waterust.net

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.androidgamesdk.GameActivity
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class MainActivity : GameActivity() {
    companion object {
        init {
            System.loadLibrary("waterust_net")
        }
    }

    private lateinit var openDocLauncher: ActivityResultLauncher<Intent>
    private lateinit var createDocLauncher: ActivityResultLauncher<Intent>

    @Volatile private var pendingLatch: CountDownLatch? = null
    @Volatile private var pendingResult: String = ""
    @Volatile private var pendingSaveStagingPath: String = ""

    private val exportUriMap = ConcurrentHashMap<String, Uri>()

    override fun onCreate(savedInstanceState: Bundle?) {
        openDocLauncher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { res ->
            var out = ""
            if (res.resultCode == Activity.RESULT_OK && res.data != null) {
                val data = res.data!!
                val uris = mutableListOf<Uri>()
                val clip = data.clipData
                if (clip != null && clip.itemCount > 0) {
                    for (i in 0 until clip.itemCount) {
                        clip.getItemAt(i).uri?.let { uris.add(it) }
                    }
                } else {
                    data.data?.let { uris.add(it) }
                }
                val copied = mutableListOf<String>()
                for (u in uris) {
                    copyUriToCache(u)?.let { copied.add(it) }
                }
                out = copied.joinToString("\n")
            }
            pendingResult = out
            pendingLatch?.countDown()
        }

        createDocLauncher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { res ->
            var out = ""
            if (res.resultCode == Activity.RESULT_OK && res.data?.data != null) {
                val uri = res.data!!.data!!
                val stage = pendingSaveStagingPath
                if (stage.isNotEmpty()) {
                    exportUriMap[stage] = uri
                    out = stage
                }
            }
            pendingResult = out
            pendingLatch?.countDown()
        }

        super.onCreate(savedInstanceState)

        // Keep app surface strictly below system status/navigation bars so top bar menus are 100% touchable
        WindowCompat.setDecorFitsSystemWindows(window, true)
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller.hide(WindowInsetsCompat.Type.statusBars())
    }

    private fun queryDisplayName(uri: Uri): String {
        var name = "imported_file"
        try {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    val idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (idx >= 0) {
                        val s = c.getString(idx)
                        if (!s.isNullOrBlank()) name = s
                    }
                }
            }
        } catch (_: Exception) {}
        return name.replace('/', '_').replace('\\', '_')
    }

    private fun copyUriToCache(uri: Uri): String? {
        return try {
            val dir = File(cacheDir, "saf_imports")
            if (!dir.exists()) dir.mkdirs()
            val name = queryDisplayName(uri)
            val dst = File(dir, name)
            contentResolver.openInputStream(uri)?.use { inp ->
                FileOutputStream(dst).use { out ->
                    inp.copyTo(out)
                }
            } ?: return null
            dst.absolutePath
        } catch (_: Exception) {
            null
        }
    }

    // Called from Rust native thread via JNI
    fun pickFileSync(allowMultiple: Boolean): String {
        val latch = CountDownLatch(1)
        pendingResult = ""
        pendingLatch = latch
        runOnUiThread {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
                putExtra(Intent.EXTRA_ALLOW_MULTIPLE, allowMultiple)
            }
            try {
                openDocLauncher.launch(intent)
            } catch (_: Exception) {
                pendingResult = ""
                latch.countDown()
            }
        }
        latch.await(180, TimeUnit.SECONDS)
        return pendingResult
    }

    // Called from Rust native thread via JNI
    fun createFileSync(suggestedName: String, mimeType: String): String {
        val dir = File(cacheDir, "saf_exports")
        if (!dir.exists()) dir.mkdirs()
        val safeName = suggestedName.ifBlank { "waterust_export.dat" }.replace('/', '_').replace('\\', '_')
        val stageFile = File(dir, "${System.currentTimeMillis()}_$safeName")
        pendingSaveStagingPath = stageFile.absolutePath

        val latch = CountDownLatch(1)
        pendingResult = ""
        pendingLatch = latch
        runOnUiThread {
            val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = mimeType.ifBlank { "application/octet-stream" }
                putExtra(Intent.EXTRA_TITLE, safeName)
            }
            try {
                createDocLauncher.launch(intent)
            } catch (_: Exception) {
                pendingResult = ""
                latch.countDown()
            }
        }
        latch.await(180, TimeUnit.SECONDS)
        return pendingResult
    }

    // Called from Rust right after writing to the staging file
    fun commitExportFile(stagingPath: String): Boolean {
        val uri = exportUriMap[stagingPath] ?: return false
        return try {
            val src = File(stagingPath)
            if (!src.exists()) return false
            contentResolver.openOutputStream(uri, "wt")?.use { out ->
                FileInputStream(src).use { inp ->
                    inp.copyTo(out)
                }
                out.flush()
            } ?: return false
            true
        } catch (_: Exception) {
            false
        }
    }
}
