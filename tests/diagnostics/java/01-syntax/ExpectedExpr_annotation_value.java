//! verdict: javac 27.0.1.1 reject h=18cd5f93485d3df1 compiler.err.annotation.missing.default.value@4:5 compiler.err.annotation.value.must.be.name.value@4:8 compiler.err.illegal.start.of.expr@4:11 compiler.err.illegal.start.of.expr@6:19 compiler.err.illegal.start.of.expr@7:11 compiler.err.illegal.start.of.expr@8:16 compiler.err.illegal.start.of.expr@9:19
@interface V { int[] value(); int other() default 0; }
class A {
    @V(1, ) int single; //~ J01008 annotation-value
    //~^ J01101
    @V(value = 1, ) int pair; //~ J01008
    @V({1,,}) int element; //~ J01008
    @V(value = ) int absent; //~ J01008
    @V(value = 1, , other = 2) int between; //~ J01008
}
