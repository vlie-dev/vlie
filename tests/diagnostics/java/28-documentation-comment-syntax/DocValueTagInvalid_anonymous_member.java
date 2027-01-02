//! tests: J28026 value-not-a-constant
//! tests: J28026 value-not-allowed-here
//! varies: a field and method declared in an anonymous class
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=acff1f57266ac12d compiler.err.dc.value.not.allowed.here@10:13 compiler.err.dc.value.not.a.constant@12:32 compiler.err.dc.value.not.a.constant@14:13
class DocValueTagInvalid_anonymous_member {
    Object anonymous = new Object() {
        /** {@value} */
        final int constant = 1;
        /** {@value} */ //~ J28026
        int nonconstant = 2;
        /** {@value #constant} {@value #nonconstant} */ //~ J28026
        int value;
        /** {@value #getClass()} */ //~ J28026
        Object illegal;
    };
}
