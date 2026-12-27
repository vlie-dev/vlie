// ===== file: k/Base.kt =====
package k

abstract class Base {
    open fun run(x: Int) {}
    protected open fun run() {}
}

abstract class Sized<T> {
    open fun put(value: Int) {}
    protected open fun put(value: T) {}
}

abstract class Guarded {
    open val Int.label: String get() = ""
    protected open val label: String = ""
}

class Impl : Base() {
    override fun run() {}
}

class Words : Sized<String>() {
    override fun put(value: String) {}
}

class Tag : Guarded() {
    override val label: String = "x"
}
class Child : base.Parent(), base.Statics {
    override fun go(text: String) {}
}
// ===== file: base/Parent.java =====
package base;

public class Parent {
    public static void go(int number) {}

    protected void go(String text) {}
}
// ===== file: base/Statics.java =====
package base;

public interface Statics {
    static void go(String text) {}
}
// ===== file: j/Use.java =====
package j;

import k.Child;
import k.Impl;
import k.Tag;
import k.Words;

class Use {
    void f(Impl i, Words w, Tag t, Child c) {
        i.run();
        //~^ J04001 protected-override
        w.put("x");
        //~^ J11002 protected-override-of-generic
        t.getLabel();
        //~^ J04001 protected-override-of-property
        c.go("x");
        //~^ J11002 protected-override-of-java-method
    }
}
