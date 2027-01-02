//! tests: J15004 wraparound-and-unicode-boundaries
//! verdict: javac 27.0.1.1 reject h=350e2ab9bb22b618 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@27:25 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@31:26 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@35:34 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@39:14 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@43:38 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@47:44
@interface ByteVal { byte value(); }
@interface CharVal { char value(); }
@interface IntVal { int value(); }
@interface LongVal { long value(); }
@interface FloatVal { float value(); }
@interface DoubleVal { double value(); }
@interface BoolVal { boolean value(); }

class FoldedAnnotationBoundaries {
    @IntVal(2147483647 + 1)
    @LongVal(9223372036854775807L + 1L)
    @ByteVal(2147483647 + 2147483647 + 2)
    @CharVal(0)
    @FloatVal(\u0031.5f + \u0032.5f)
    @DoubleVal(\u0031.5 + \u0032.5d)
    @BoolVal(\u0074rue && !\u0066alse)
    int legalWrapAndCharMin;

    @ByteVal(\u0031.5f + \u0030.5f == 2.0f ? 127 : 128)
    int legalUnicodeEscapedFloatBranch;

    @CharVal(0xFFFF)
    int legalCharMax;

    @ByteVal(2147483647 + 1)
    //~^ J15004 wraparound-and-unicode-boundaries
    int intOverflowOutOfByteRange;

    @ByteVal(-2147483648 - 1)
    //~^ J15004 wraparound-and-unicode-boundaries
    int intUnderflowOutOfByteRange;

    @IntVal(9223372036854775807L + 1L)
    //~^ J15004 wraparound-and-unicode-boundaries
    int longOverflowNotAssignableToInt;

    @CharVal(-1)
    //~^ J15004 wraparound-and-unicode-boundaries
    int belowCharRange;

    /* 🚀 non-BMP prefix */ @CharVal(\u0036\u0035\u0035\u0033\u0036)
    //                              ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J15004 wraparound-and-unicode-boundaries
    int aboveCharRangeWithSupplementaryAndUnicodeEscape;

    @ByteVal(\u0031.5d + \u0030.5d == 3.0d ? 127 : 128)
    //~^ J15004 wraparound-and-unicode-boundaries
    int unicodeEscapedDoubleBranchOutOfByteRange;
}
