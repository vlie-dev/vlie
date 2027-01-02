//! tests: J13005 private-own-method-suppresses-conflicts
//! tests: J13029 static-own-method-suppresses-conflicts
//! verdict: javac 27.0.1.1 reject h=c7a7aa619cc7f7b5 compiler.err.override.weaker.access(compiler.misc.cant.implement,-)@8:18 compiler.err.override.static(compiler.misc.cant.implement,-)@12:17 compiler.err.override.weaker.access(compiler.misc.cant.implement,-)@19:18 compiler.err.override.static(compiler.misc.cant.implement,-)@23:17 compiler.err.override.weaker.access(compiler.misc.cant.implement,-)@30:17 compiler.err.override.static(compiler.misc.cant.implement,-)@34:16 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@43:18 compiler.err.override.static(compiler.misc.cant.override,-)@47:17
interface A { default void m() {} }
interface B { default void m() {} }

class PrivateOwn implements A, B {
    private void m() {} //~ J13005 private-own-method-suppresses-conflicts
}

class StaticOwn implements A, B {
    static void m() {} //~ J13029 static-own-method-suppresses-conflicts
}

interface DefI { default void da() {} }
interface AbsI { void da(); }

abstract class PrivateSuppressesDefaultAndAbstract implements DefI, AbsI {
    private void da() {} //~ J13005 private-own-method-suppresses-conflicts
}

abstract class StaticSuppressesDefaultAndAbstract implements DefI, AbsI {
    static void da() {} //~ J13029 static-own-method-suppresses-conflicts
}

interface RetInt { int r(); }
interface RetLong { long r(); }

abstract class PrivateSuppressesIncompatibleReturns implements RetInt, RetLong {
    private int r() { return 0; } //~ J13005 private-own-method-suppresses-conflicts
}

abstract class StaticSuppressesIncompatibleReturns implements RetInt, RetLong {
    static int r() { return 0; } //~ J13029 static-own-method-suppresses-conflicts
}

class Box<T> {
    public void put(T x) {}
    public void put(String x) {}
}

class PrivateCollision extends Box<String> {
    private void put(String x) {} //~ J13005 private-own-method-suppresses-conflicts
}

class StaticCollision extends Box<String> {
    static void put(String x) {} //~ J13029 static-own-method-suppresses-conflicts
}
