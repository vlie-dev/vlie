//! tests: K10005 vararg-providers-in-overloaded-call
//! verdict: kotlinc 2.4.20 accept h=51a972e70436cd6d
//! from: jooby tests/src/test/kotlin/io/jooby/kt/KoobyTest.kt
//! expect: none
open class Base
class App : Base() {
    fun get(path: String, handler: () -> String) = handler()
}
class Web : Base()
class Mode
class Server
fun runApp(args: Array<String>, init: App.() -> Unit) {}
fun runApp(args: Array<String>, mode: Mode, init: App.() -> Unit) {}
fun runApp(args: Array<String>, server: Server, init: App.() -> Unit) {}
fun runApp(args: Array<String>, server: Server, mode: Mode, init: App.() -> Unit) {}
fun <T : Base> runApp(args: Array<String>, provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, mode: Mode, provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, server: Server, provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, server: Server, mode: Mode, provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, vararg provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, mode: Mode, vararg provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, server: Server, vararg provider: () -> T) {}
fun <T : Base> runApp(args: Array<String>, server: Server, mode: Mode, vararg provider: () -> T) {}

fun <T : Base> boot(vararg provider: () -> T): T = provider[0]()
fun <T : Base> boot(mode: Mode, vararg provider: () -> T): T = provider[0]()
class Host {
    fun <T : Base> start(vararg provider: () -> T): T = provider[0]()
    fun <T : Base> start(mode: Mode, vararg provider: () -> T): T = provider[0]()
}
class Group<T : Base> {
    constructor(vararg provider: () -> T)
    constructor(mode: Mode, vararg provider: () -> T)
}
fun need(app: App) {}

fun check(mode: Mode, server: Server, host: Host) {
    val provider = { App() }
    runApp(emptyArray(), provider, provider)
    runApp(emptyArray(), mode, provider, provider)
    runApp(emptyArray(), server, provider, provider)
    runApp(emptyArray(), server, mode, provider, provider)
    runApp(emptyArray(), provider)
    runApp(emptyArray(), mode, provider)
    runApp(emptyArray()) { get("/") { "" } }
    runApp(emptyArray(), server, mode) { get("/") { "" } }

    val web = { Web() }
    need(boot(provider, provider))
    need(boot({ App() }, { App() }))
    need(boot(mode, { App() }, provider))
    val mixed: Base = boot(provider, web)
    val mixedLiterals: Base = boot(mode, { App() }, { Web() })
    need(host.start(provider, provider))
    need(host.start(mode, { App() }, provider))
    Group(provider, provider)
    Group(mode, provider, web)
}
