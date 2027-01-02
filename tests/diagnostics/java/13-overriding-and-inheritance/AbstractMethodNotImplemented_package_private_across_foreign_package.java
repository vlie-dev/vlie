//! tests: J13008 package-private-across-foreign-package
//! verdict: javac 27.0.1.1 reject h=a6fd945bf22f518c compiler.err.does.not.override.abstract@18:8
// ===== file: a/Base.java =====
package a;

public abstract class Base {
    abstract void f();
}

// ===== file: b/Mid.java =====
package b;

public abstract class Mid extends a.Base {}

// ===== file: a/Sub.java =====
package a;

public class Sub extends b.Mid {}
//~^ J13008 package-private-across-foreign-package
