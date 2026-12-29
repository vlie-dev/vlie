//! tests: J15004 int-constant-out-of-char-range
//! verdict: javac 27.0.1.1 reject h=096edb48f0be4234 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@7:15 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@10:15
@interface CharOnly {
    char c();
}

@CharOnly(c = 70000) //~ J15004 int-constant-out-of-char-range
class TooBigForChar {}

@CharOnly(c = 0L) //~ J15004 int-constant-out-of-char-range
class LongForChar {}
