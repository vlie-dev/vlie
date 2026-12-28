//! tests: K46001 suppressed-by-all
// ===== file: PlatformBox.java =====
package test;

public class Box {}

public class Factory {
    public Box make() {
        return new Box();
    }
}

// ===== file: consumer.kt =====
package test

@Suppress("all")
fun suppressesAdvisoryButKeepsKotlincMirror(factory: Factory, x: Int): Int {
    val b: Box = factory.make()
    return b.hashCode() + (x / 0) //~ K32001
}

fun unsuppressedOutsideScope(factory: Factory): Box {
    val b: Box = factory.make()
              // ^^^^^^^^^^^^^^ K46001
    return b
}
