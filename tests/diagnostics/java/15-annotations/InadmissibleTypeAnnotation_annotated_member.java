//! tests: J15041 annotated-member-type
//! verdict: javac 27.0.1.1 reject h=84533a7c1015d4e8 compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation.1,-)@11:16 compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation.1,-)@13:15 compiler.err.type.annotation.inadmissible(compiler.misc.type.annotation.1,-)@15:15
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
class Holder {
    @Target(ElementType.TYPE_USE)
    @interface Use {}
    interface Outer {
        interface Inner {}
    }
    @Use Outer.@Use Inner field;
//~^ J15041 annotated-member-type
    @Use Outer.Inner @Use [] array;
//~^ J15041 annotated-member-type
    @Use Outer.Inner[] plain;
//~^ J15041 annotated-member-type
    Outer.@Use Inner[] admissible;
}
