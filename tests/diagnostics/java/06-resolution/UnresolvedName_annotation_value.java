//! verdict: javac 27.0.1.1 reject h=1f7692cd80f8c448 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@10:11 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@12:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@14:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@16:13 compiler.err.enum.annotation.must.be.enum.constant@16:24 compiler.err.cant.resolve(-,kindname.variable)@20:7
import java.lang.annotation.Target;

@interface Mark {
    int value() default 0;
    String text() default "";
}

class Values {
    @Mark(MISSING) int simple;
//        ^ J06004 annotation-value-undeclared-name
    @Mark(text = Missing.TEXT) int qualifier;
//               ^ J06004 annotation-value-undeclared-qualifier
    @Mark(1 + MISSING) int operand;
//            ^ J06004 annotation-value-undeclared-name
    @Target(ElementType.TYPE_USE) @interface Use {}
//          ^ J06004 annotation-value-undeclared-qualifier
}

@Mark(OWN)
//    ^ J06004 class-annotation-outside-the-class-scope
class Annotated {
    static final int OWN = 1;
}
