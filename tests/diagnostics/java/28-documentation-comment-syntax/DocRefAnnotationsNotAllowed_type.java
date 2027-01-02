//! tests: J28012 annotated-type
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=a19265b36d79e4e1 compiler.err.dc.ref.annotations.not.allowed@6:23 compiler.err.dc.ref.annotations.not.allowed@10:20 compiler.err.dc.ref.annotations.not.allowed@14:35 compiler.err.dc.ref.annotations.not.allowed@18:53 compiler.err.dc.ref.annotations.not.allowed@22:20
/** Checks. */
interface Checks {
    /** Doc 😀 {@link @Deprecated String}. */
    //~^ J28012 annotated-type
    int PLAIN = 1;

    /** Doc {@link @Deprecated String#length()}. */
    //~^ J28012 annotated-type
    int OWNER = 1;

    /** Doc {@link java.util.List<@Deprecated String>}. */
    //~^ J28012 annotated-type
    int ARGUMENT = 1;

    /** Doc {@link java.util.Map<@Deprecated String,@Deprecated String>}. */
    //~^ J28012 annotated-type
    int LAST = 1;

    /** Doc {@link @Deprecated String[}. */
    //~^ J28012 annotated-type
    int MALFORMED = 1;
}
