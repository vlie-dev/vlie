//! tests: J06004 annotation-value-of-unresolved-annotation
//! verdict: javac 27.0.1.1 reject h=4b30d16c45b8e715 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@6:6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@6:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@11:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@16:6
class Values {
    static final int KNOWN = 1;

    @Target(ElementType.TYPE_USE)
//   ^ J06007 unresolved-annotation-type
//          ^ J06004 annotation-value-of-unresolved-annotation
    @interface A {}

    @Missing(value = UNKNOWN, other = KNOWN)
//   ^ J06007 unresolved-annotation-type
//                   ^ J06004 annotation-value-of-unresolved-annotation
    int field;

    @Missing(Values.KNOWN + KNOWN)
//   ^ J06007 unresolved-annotation-type
    int known;
}
