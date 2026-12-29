//! tests: K46001 asserted-value
//! expect: none
// ===== file: PlatformBox.java =====
package test;

public class Box {
}

public class Factory {
    public Box make() {
        return new Box();
    }
}

// ===== file: consumer.kt =====
package test

fun f(factory: Factory) {
    val b: Box = factory.make()!!
}
