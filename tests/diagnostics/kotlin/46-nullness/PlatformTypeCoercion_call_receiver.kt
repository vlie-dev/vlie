//! tests: K46001 call-receiver
// ===== file: PlatformBox.java =====
package test;

public class Box {
    public void use() {
    }
}

public class Factory {
    public Box make() {
        return new Box();
    }
}

// ===== file: consumer.kt =====
package test

fun f(factory: Factory) {
    factory.make().use()
 // ^^^^^^^^^^^^^^^^^^^^ K46001
}
