//! tests: J15004 int-constant-out-of-char-range
//! varies: constant narrowing of signed and computed int expressions in a byte array
//! verdict: javac 27.0.1.1 reject h=3431bcbda35b4a74 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@7:8 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@8:9 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@9:11 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@10:8
@interface A { byte[] value(); }
class C {
    @A({-128, (127), 63+64, ~127}) int valid;
    @A(-129) int badSign; //~ J15004
    @A((128)) int badParen; //~ J15004
    @A(127+1) int badSum; //~ J15004
    @A(~128) int badComplement; //~ J15004
}
