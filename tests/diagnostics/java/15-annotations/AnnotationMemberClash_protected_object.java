//! verdict: javac 27.0.1.1 reject h=e133046644641810 compiler.err.intf.annotation.member.clash@3:9 compiler.err.intf.annotation.member.clash@4:9
@interface A {
    int clone(); //~ J15015 element-named-protected-object-method
    int finalize(); //~ J15015 element-named-protected-object-method
}
