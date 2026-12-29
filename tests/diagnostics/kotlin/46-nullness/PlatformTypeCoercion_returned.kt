//! tests: K46001 returned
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

fun f(factory: Factory): Box {
    return factory.make()
        // ^^^^^^^^^^^^^^ K46001
}
