//! tests: K10006 operator-callbacks-take-operator-targets
//! verdict: kotlinc 2.4.20 accept h=b9006bd328d8a18d
//! expect: none
class App { fun get() = "" }

class Host {
    fun plus(provider: () -> String) = this
    operator fun <T : CharSequence> plus(init: App.() -> T) = this

    fun minus(provider: (Int) -> String) = this

    fun plusAssign(init: (Int) -> Unit) {}

    @JvmName("plainGet")
    fun get(index: Int, init: (Int) -> String) = ""
    operator fun <T : CharSequence> get(index: Int, init: App.() -> T) = ""
}

class Scale {
    fun timesAssign(init: (Int) -> Unit) {}
    operator fun times(init: App.() -> Unit) = this
}

operator fun Host.minus(init: App.() -> Unit) = this
operator fun Host.plusAssign(init: App.() -> Unit) {}

fun check(host: Host) {
    host + { get() }
    host - { get() }
    host += { get() }
    host[1, { get() }]
    var scale = Scale()
    scale *= { get() }
}
