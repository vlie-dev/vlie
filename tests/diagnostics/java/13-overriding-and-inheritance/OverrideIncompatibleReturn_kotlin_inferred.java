// ===== file: Base.kt =====
open class Base {
    open fun count() = 1
    open fun ok() = 2
}
// ===== file: Child.java =====
class Child extends Base {
    public long count() { return 1; } //~ J13004 inferred-primitive-return
    public int ok() { return 2; }
}
