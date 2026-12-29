//! tests: K46001 expression-body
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

fun f(factory: Factory): Box = factory.make()
                            // ^^^^^^^^^^^^^^ K46001
