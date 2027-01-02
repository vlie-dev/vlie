//! tests: J15028 callable-header-parameter
//! tests: J15028 qualified-local-field
//! tests: J15028 reference-concatenation
//! tests: J06006 missing-local-field
//! verdict: javac 27.0.1.1 reject h=18b17c78807f8519 compiler.err.attribute.value.must.be.constant@11:15 compiler.err.attribute.value.must.be.constant@14:15 compiler.err.attribute.value.must.be.constant@17:28 compiler.err.attribute.value.must.be.constant@26:19 compiler.err.attribute.value.must.be.constant@32:19 compiler.err.attribute.value.must.be.constant@43:24 compiler.err.attribute.value.must.be.constant@45:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@47:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@49:24
class AnnotationScopes {
    @interface IntValue { int value(); }
    @interface TextValue { java.lang.String value(); }

    static final int n = 1;
    @IntValue(n)
    //~^ J15028 callable-header-parameter
    AnnotationScopes(int n) {}
    @IntValue(n)
    //~^ J15028 callable-header-parameter
    void direct(final int n) {}
    void onParam(@IntValue(n) int n) {}
    //~^ J15028 callable-header-parameter
    @IntValue(n) void readsField() {}
    interface IntFn { Object apply(int n); }
    IntFn shadowedInExprLambda = (int n) -> new Object() {
        static final int n = 7;
        @IntValue(n) int shadowed;
    };
    IntFn unshadowedInExprLambda = (int n) -> new Object() {
        @IntValue(n)
        //~^ J15028 callable-header-parameter
        int readsOuterParam;
    };
    static class String {}
    static String custom;
    @TextValue("" + custom)
    //~^ J15028 reference-concatenation
    void concatenate() {}
    void local() {
        class Local {
            static final int CONSTANT = 1;
            static int MUTABLE;
            static class Nested { static int MUTABLE; }
            static int call() { return 1; }
        }
        @IntValue(Local.CONSTANT) int good;
        @IntValue(Local.MUTABLE) int bad;
        //~^ J15028 qualified-local-field
        @IntValue(Local.Nested.MUTABLE) int other;
        //~^ J15028 qualified-local-field
        @IntValue(Local.MISSING) int missing;
        //~^ J06006 missing-local-field
        @IntValue(Local.call) int method;
        //~^ J06006 missing-local-field
    }
}
