//! tests: J15041 static-member-type-on-lambda-parameter
//! verdict: javac 27.0.1.1 reject h=11d6db1f811950ca compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation,-)@18:48
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.Consumer;

class Holder {
    @Target(ElementType.TYPE_USE)
    @interface Use {}

    @Target(ElementType.TYPE_USE)
    @interface Use2 {}

    interface Outer {
        interface Inner {}
    }

    Consumer<Outer.Inner> c = (@Use @Use2 Outer.Inner x) -> {};
    //~^ J15041 static-member-type-on-lambda-parameter
}
