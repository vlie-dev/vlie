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

fun <T> T.asValue(): T = this
fun <T : Any> T.boundedValue(): T = this
fun Box?.acceptNullable() {}
fun Box.acceptNonNull() {}

fun extensions(factory: Factory) {
    val box = factory.make()
    box.asValue()
    box.boundedValue()
    box.asValue<Box>() //~ K46001
    box.acceptNullable()
    box.acceptNonNull() //~ K46001
}
