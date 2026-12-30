//! tests: J08002 wider-literal-to-narrower-type
//! verdict: javac 27.0.1.1 reject h=5ce53bc4c2dbb536 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@4:20 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@6:22 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@8:24 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@10:25
class Literals {
    int fromLong = 1L;
    //~^ J08002 wider-literal-to-narrower-type
    long fromFloat = 1.5f;
    //~^ J08002 wider-literal-to-narrower-type
    float fromDouble = 1.5;
    //~^ J08002 wider-literal-to-narrower-type
    byte byteFromLong = 1L;
    //~^ J08002 wider-literal-to-narrower-type
    long sameType = 1L;
    float widenedLong = 1L;
    double widenedFloat = 1.5f;
}
