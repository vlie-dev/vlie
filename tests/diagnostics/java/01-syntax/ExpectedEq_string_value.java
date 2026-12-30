//! verdict: javac 27.0.1.1 reject h=a07dd215a7864558 compiler.err.annotation.value.must.be.name.value@4:15 compiler.err.expected@4:19
class A {
    @interface V { String name() default ""; int a() default 0; }
    @V(a = 1, name"two") int string; //~ J01025 element-pair-without-equals
    //~^ J01101
}
