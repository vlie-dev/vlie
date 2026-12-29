//! tests: J06007 annotation-value-missing-class-of-package
//! verdict: javac 27.0.1.1 reject h=47d50b851ef1afc1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:20
@interface Mark { int value(); }
class Values {
    @Mark(java.util.MISSING.X) int f;
//                  ^^^^^^^ J06007 annotation-value-missing-class-of-package
    @Mark(java.lang.Integer.MAX_VALUE) int g;
}
