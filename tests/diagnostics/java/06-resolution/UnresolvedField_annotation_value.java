//! verdict: javac 27.0.1.1 reject h=98b23e972e5813f3 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@9:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@11:18
@interface Mark {
    int value() default 0;
}

class Values {
    static final int KNOWN = 1;

    @Mark(Values.UNKNOWN) int own;
//               ^ J06006 annotation-value-missing-member
    @Mark(Integer.NO_SUCH_VALUE) int jdk;
//                ^ J06006 annotation-value-missing-member
}
