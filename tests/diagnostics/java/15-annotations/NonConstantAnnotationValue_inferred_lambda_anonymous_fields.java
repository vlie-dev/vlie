//! tests: J15028 inferred-lambda-anonymous-field
//! verdict: javac 27.0.1.1 reject h=ce5b250cfb3d4e45 compiler.err.attribute.value.must.be.constant@11:17 compiler.err.attribute.value.must.be.constant@17:17
class InferredLambdaAnonymousFields {
    @interface IntVal { int value(); }

    interface IntFn { Object apply(int n); }

    static final int n = 99;

    IntFn inferredBad = (n) -> new Object() {
        @IntVal(n)
        //~^ J15028 inferred-lambda-anonymous-field
        int readsInferredParam;
    };

    IntFn varBad = (var n) -> new Object() {
        @IntVal(n)
        //~^ J15028 inferred-lambda-anonymous-field
        int readsVarParam;
    };

    IntFn inferredShadowed = (n) -> new Object() {
        static final int n = 1;
        @IntVal(n)
        int shadowedOk;
    };

    IntFn varShadowed = (var n) -> new Object() {
        static final int n = 2;
        @IntVal(n)
        int shadowedOk;
    };
}
