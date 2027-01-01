// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Source of ktor-receivers.klib, compiled with KotlinMetadataCompiler 2.4.20,
// -Xmetadata-klib -language-version 2.3 -module-name ktor-receivers,
// against kotlin-stdlib-js.klib. This reduces the library call forms to
// the metadata declarations needed by the consumer.
package fixture.ktor

class Application
interface Route
interface Routing : Route
class RoutingContext(val call: RoutingCall)
interface RoutingCall

typealias Handler = suspend RoutingContext.() -> Unit

interface Engine
open class Configuration
interface EngineFactory<out E : Engine, C : Configuration>
object CIO : EngineFactory<Engine, Configuration>
class EmbeddedServer<E : Engine, C : Configuration>

@Deprecated("Use the suspending module", level = DeprecationLevel.HIDDEN)
fun <E : Engine, C : Configuration> embeddedServer(
    factory: EngineFactory<E, C>, port: Int = 80, host: String = "localhost",
    watchPaths: List<String> = emptyList(), module: Application.() -> Unit
): EmbeddedServer<E, C> = error("fixture")

fun <E : Engine, C : Configuration> embeddedServer(
    factory: EngineFactory<E, C>, port: Int = 80, host: String = "localhost",
    watchPaths: List<String> = emptyList(), module: suspend Application.() -> Unit
): EmbeddedServer<E, C> = error("fixture")

fun Application.routing(block: Routing.() -> Unit): Routing = error("fixture")
fun Route.post(body: Handler): Route = this
fun Route.post(path: String, body: Handler): Route = this
suspend fun RoutingCall.respondText(text: String) {}

interface ValuesBuilder {
    fun append(name: String, value: String)
}
interface ParametersBuilder : ValuesBuilder
interface Parameters {
    companion object {
        inline fun build(builder: ParametersBuilder.() -> Unit): Parameters = error("fixture")
    }
}

open class TestApplicationBuilder {
    @Deprecated("Use the suspending module", level = DeprecationLevel.HIDDEN)
    fun application(block: Application.() -> Unit) {}
    fun application(block: suspend Application.() -> Unit) {}
}
class ApplicationTestBuilder : TestApplicationBuilder()
fun testApplication(block: suspend ApplicationTestBuilder.() -> Unit) {}

// Other declaration kinds share the same source-visibility rule.
class Compatibility {
    constructor()
    @Deprecated("Hidden", level = DeprecationLevel.HIDDEN)
    constructor(value: String) : this()

    @Deprecated("Hidden", level = DeprecationLevel.HIDDEN)
    var hiddenProperty: String = ""

    @Deprecated("Warning", level = DeprecationLevel.WARNING)
    val warningProperty: String = ""

    @Deprecated("Error", level = DeprecationLevel.ERROR)
    fun errorFunction() {}
}

@Deprecated("Hidden", level = DeprecationLevel.HIDDEN)
val hiddenTopLevel: String = ""

@Deprecated("Warning")
fun warningFunction() {}
