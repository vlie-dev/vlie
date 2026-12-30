//! verdict: javac 27.0.1.1 reject h=ba3a1a330bc2a594 compiler.err.annotation.value.must.be.name.value@5:16 compiler.err.annotation.value.must.be.name.value@6:15 compiler.err.annotation.value.must.be.name.value@7:19
class A {
    static final int ONE = 1;
    @interface V { int a() default 0; int b() default 0; }
    @V(a = 1, A.ONE) int qualified; //~ J01101 value-without-name-among-several
    @V(a = 1, ONE) int simple; //~ J01101
    @V(a = 1, ONE + 1) int operator; //~ J01101
}
