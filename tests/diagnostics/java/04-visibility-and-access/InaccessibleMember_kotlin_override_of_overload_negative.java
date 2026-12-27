//! expect: none
//! tests: J04001 override-beside-private-overload
// ===== file: k/Base.kt =====
package k

class Crate
class Box
class Stamp

abstract class Base {
    private fun run(x: Int) {}
    open fun run() {}

    private fun size(values: Crate) {}
    open fun size(values: Box) {}

    private val title: String = ""
}

abstract class Sized<T> {
    private fun put(value: Int) {}
    protected open fun put(value: Stamp) {}
    open fun put(value: T) {}
}

class Impl : Base() {
    override fun run() {}
    override fun size(values: Box) {}
}

class Words : Sized<String>() {
    override fun put(value: String) {}
}

interface Named {
    fun getName(): String
    fun setUp(vararg flags: Int)
}

abstract class Hidden {
    private fun getName(): String = ""
    private fun setUp(vararg flags: Int) {}
}

class Both : Hidden(), Named {
    override fun getName(): String = ""
    override fun setUp(vararg flags: Int) {}
}
abstract class Narrow {
    protected open fun both() {}
}

interface Wide {
    fun both()
}

class Meet : Narrow(), Wide {
    override fun both() {}
}
// ===== file: j/Use.java =====
package j;

import k.Both;
import k.Box;
import k.Impl;
import k.Meet;
import k.Words;

// An override takes the visibility of the member it overrides, never that of
// a private member or another overload with its name.
class Use {
    void f(Impl i, Words w, Both b, Box s, Meet m) {
        i.run();
        m.both();
        i.size(s);
        w.put("x");
        b.getName();
        b.setUp(1, 2);
    }
}
