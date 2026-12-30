//! tests: K10005 vararg-providers-outside-the-bound-are-flagged
//! verdict: kotlinc 2.4.20 reject h=7a77fdbfa0e36aed NONE_APPLICABLE@15:5 NONE_APPLICABLE@16:5 RETURN_TYPE_MISMATCH@17:23 ARGUMENT_TYPE_MISMATCH@18:10
open class Base
class App : Base()
class Web : Base()
class Other
class Mode
fun <T : Base> boot(vararg provider: () -> T): T = provider[0]()
fun <T : Base> boot(mode: Mode, vararg provider: () -> T): T = provider[0]()
fun need(app: App) {}
fun check(mode: Mode) {
    val app = { App() }
    val web = { Web() }
    val other = { Other() }
    boot(app, other) //~ K10005
    boot(mode, other, other) //~ K10005
    boot({ App() }, { Other() }) //~ K10005
    need(boot(app, web)) //~ K11003
}
