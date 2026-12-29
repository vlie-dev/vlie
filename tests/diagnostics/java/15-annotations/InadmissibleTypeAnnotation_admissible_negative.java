//! tests: J15041 admissible-type-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7b8f7d027b1fbe24
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
class Holder {
    @Target(ElementType.TYPE_USE)
    @interface Use {}
    @Target({ElementType.TYPE_USE, ElementType.FIELD})
    @interface Both {}
    interface Outer {
        interface Inner {}
    }
    class Owner {
        class Member {}
    }
    @Use Outer plain;
    Outer.@Use Inner placed;
    @Use Owner.Member inner;
    @Both Outer.Inner declaration;
}
