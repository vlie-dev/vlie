//! verdict: javac 27.0.1.1 reject h=adf5cf85c64f0c38 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@4:16
class PrimitiveInstanceofOperandPreviewOff {
    boolean f(int i) {
        return i instanceof Integer;
//~^ J27011 primitive-instanceof-operand-preview-off
    }
}
