//! tests: J14012 valid-canonical-and-other-constructors
//! tests: J14013 matching-public-accessor
//! varies: inherited enclosing types, unbounded wildcards and type-use annotations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f637a93d8c466084
import java.lang.annotation.*;
@Target(ElementType.TYPE_USE) @interface A {}
class Box<T> { class Member<U> {} }
class Left {} class Right {} class Child extends Box<Left> {}
record OuterType(Box<Left>.Member<Right> value) {
    OuterType(Child.Member<Right> value) { this.value = value; }
    public Child.Member<Right> value() { return value; }
}
record Wildcard(Box<?> value) {
    Wildcard(Box<? extends Object> value) { this.value = value; }
    public Box<? extends Object> value() { return value; }
}
record Annotated(int @A [] values) {
    Annotated(int[] values) { this.values = values; }
    public int[] values() { return values; }
}
