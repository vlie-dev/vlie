package org.vlie.corpus

import java.io.IOException
import java.nio.file.Files
import java.nio.file.Path

enum class State(val label: String) {
    IDLE("free"),
    RUNNING("busy"),
    DONE("free"),
}

abstract class Worker<T : Comparable<T>>(private val limit: Int = 10) : Runnable, AutoCloseable {
    protected val items = ArrayList<T>()

    @Volatile
    var state = State.IDLE
        private set

    private var failures = 0

    fun interface Step<T> {
        @Throws(IOException::class)
        fun apply(input: T): T
    }

    protected abstract fun handle(item: T)

    override fun run() {
        state = State.RUNNING
        outer@ for ((index, item) in items.withIndex()) {
            try {
                handle(item)
            } catch (e: IOException) {
                if (++failures > limit) break@outer
                continue
            } finally {
                state = if (index == items.lastIndex) State.DONE else State.RUNNING
            }
        }
    }

    override fun close() {
        synchronized(this) { items.clear() }
        val any: Any = items
        if (any is List<*> && any.isNotEmpty()) error("not cleared")
    }

    companion object {
        const val LIMIT = 10

        fun lines(path: Path): Long = Files.newBufferedReader(path).use { reader ->
            var lines = 0L
            while (true) {
                val c = reader.read()
                if (c == -1) break
                if (c == '\n'.code) lines++
            }
            lines
        }
    }
}

suspend fun <T> retry(times: Int, block: suspend () -> T): T {
    repeat(times - 1) {
        runCatching { return block() }
    }
    return block()
}

typealias Handler = (String) -> Unit

val handlers: Map<String, Handler> = mapOf(
    "print" to ::println,
    "ignore" to { _ -> },
)
