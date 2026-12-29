//! tests: K46001 reassigned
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
    var b: Box = factory.make()!!
    b = factory.make()
     // ^^^^^^^^^^^^^^ K46001
}
