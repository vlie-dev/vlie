//! verdict: javac 25.0.5 reject h=eef800fce1c1307c compiler.err.annotation.missing.default.value@4:5 compiler.err.annotation.value.must.be.name.value@4:8 compiler.err.illegal.start.of.expr@4:11 compiler.err.illegal.start.of.expr@5:19 compiler.err.illegal.start.of.expr@6:11 compiler.err.illegal.start.of.expr@7:16
@interface V { int[] value(); }
class A {
    @V(1, ) int single; //~ J01008 annotation-value
    @V(value = 1, ) int pair; //~ J01008
    @V({1,,}) int element; //~ J01008
    @V(value = ) int absent; //~ J01008
}
