//! verdict: javac 27.0.1.1 reject h=ced1fdb63c041579 compiler.err.duplicate.annotation.missing.container@3:17 compiler.err.duplicate.annotation.missing.container@3:23
@interface Role {}
class C { @Role @Role @Role void m() {} }
             // ^^^^^ J15006 repeat-on-method
                   // ^^^^^ J15006 repeat-on-method
