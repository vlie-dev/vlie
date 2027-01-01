//! verdict: javac 27.0.1.1 reject h=c9a470f9f159f0af compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation,-)@14:31 compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation,-)@16:25
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
class Holder {
    @Target(ElementType.FIELD)
    @interface Mark {}
    @Target(ElementType.TYPE_USE)
    @interface First {}
    @Target(ElementType.TYPE_USE)
    @interface Second {}
    interface Outer {
        interface Inner {}
    }
    @Mark @First @Second Outer.Inner field;
    //~^ J15041 static-member-type
    @Second @First Outer.Inner other;
    //~^ J15041 static-member-type
}
