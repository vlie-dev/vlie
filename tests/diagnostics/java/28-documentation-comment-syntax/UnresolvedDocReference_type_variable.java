//! tests: J28023 member-of-type-variable
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=333fb541ab781504 compiler.err.dc.ref.not.found@7:69 compiler.err.dc.ref.not.found@11:16

/** Holds. */
class UnresolvedDocReferenceTypeVariable {
    /** {@link E#run} {@link E#compareTo} {@link E#hashCode} {@link E#nope} */
    //~^ J28023 member-of-type-variable
    <E extends U, U extends Object & Runnable & Comparable<String>> void f() {}

    /** {@link T#hashCode} */
    //~^ J28023 member-of-type-variable
    <T extends Runnable> void g() {}
}
