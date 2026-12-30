//! verdict: javac 27.0.1.1 reject h=389160c226c5eb9a compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation.1,-)@10:15
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
class Holder {
    @Target(ElementType.TYPE_USE)
    @interface Use {}
    interface Outer {
        interface Inner {}
    }
    @Use Outer.Inner field;
    //~^ J15041 static-member-type
}
