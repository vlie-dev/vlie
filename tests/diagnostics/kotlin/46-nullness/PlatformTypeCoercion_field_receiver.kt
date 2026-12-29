//! tests: K46001 field-receiver
// ===== file: PlatformBox.java =====
package test;

public class Box {
}

public class Container {
    public Box box = new Box();
}

public class Factory {
    public Container make() {
        return new Container();
    }
}

// ===== file: consumer.kt =====
package test

fun f(factory: Factory) {
    factory.make().box
 // ^^^^^^^^^^^^^^^^^^ K46001
}
