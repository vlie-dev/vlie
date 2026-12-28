// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-java-overloads.jar, compiled with
// `kotlinc Overloads.kt -module-name overloads -d ../kotlin-java-overloads.jar`.
package lib.overloads

interface Call {
    fun interface Factory {
        fun newCall(): Call
    }
}

interface OtherFactory

open class Client : Call.Factory {
    override fun newCall(): Call = throw UnsupportedOperationException()
}

open class DualClient : Call.Factory, OtherFactory {
    override fun newCall(): Call = throw UnsupportedOperationException()
}

interface EventSource {
    interface Factory
}

object EventSources {
    @Deprecated(
        message = "required for binary-compatibility!",
        level = DeprecationLevel.HIDDEN,
    )
    @JvmStatic
    fun createFactory(client: Client): EventSource.Factory =
        throw UnsupportedOperationException()

    @JvmStatic
    fun createFactory(callFactory: Call.Factory): EventSource.Factory =
        throw UnsupportedOperationException()
}

object VisibleOverloads {
    @JvmStatic
    fun pick(client: Client): String = "client"

    @JvmStatic
    fun pick(callFactory: Call.Factory): Int = 0
}

object AmbiguousOverloads {
    @JvmStatic
    fun pick(a: Call.Factory): EventSource.Factory =
        throw UnsupportedOperationException()

    @JvmStatic
    fun pick(b: OtherFactory): EventSource.Factory =
        throw UnsupportedOperationException()
}
