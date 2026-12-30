//! tests: J15041 admissible-type-annotation-on-lambda-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bd38ef7e06939316
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.Consumer;

class Holder {
    @Target(ElementType.TYPE_USE)
    @interface Use {}

    @Target({ElementType.PARAMETER, ElementType.TYPE_USE})
    @interface DeclAndUse {}

    interface Outer {
        interface Inner {}
    }

    Consumer<Outer.Inner> onMember = (Outer.@Use Inner x) -> {};
    Consumer<Outer.Inner> alsoDecl = (@DeclAndUse Outer.Inner x) -> {};
}
