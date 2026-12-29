//! tests: K13003 type-parameter-bounds
//! varies: the bounds name the class's type arguments, stand in another order, or are a Java method's.
//! verdict: kotlinc 2.4.20 reject h=11987bb2eee2b48d NOTHING_TO_OVERRIDE@30:5 NOTHING_TO_OVERRIDE@51:5 NOTHING_TO_OVERRIDE@54:5
// ===== file: Handler.java =====
public class Handler {
    public <T extends Number> void number(T value) {}

    public <T> void any(T value) {}

    public <T extends Comparable<T>> void sorted(T value) {}
}
// ===== file: Use.kt =====
interface Left

interface Right

open class Base<A> {
    open fun <T : A> byClass(value: T) {}

    open fun <T> both(value: T) where T : Left, T : Right {}

    open fun <T : A> narrowed(value: T) {}
}

class Child : Base<CharSequence>() {
    override fun <T : CharSequence> byClass(value: T) {}

    override fun <T> both(value: T) where T : Right, T : Left {}

    override fun <T : String> narrowed(value: T) {}
    //                        ^^^^^^^^ K13003 type-parameter-bounds
}

class Nullable : Handler() {
    override fun <T : Number?> number(value: T) {}

    override fun <T> any(value: T) {}

    override fun <T : Comparable<T>> sorted(value: T) {}
}

class NonNull : Handler() {
    override fun <T : Number> number(value: T) {}

    override fun <T : Any> any(value: T) {}

    override fun <T : Comparable<T>?> sorted(value: T) {}
}

class Differing : Handler() {
    override fun <T> number(value: T) {}
    //               ^^^^^^ K13003 type-parameter-bounds

    override fun <T : String> any(value: T) {}
    //                        ^^^ K13003 type-parameter-bounds
}
