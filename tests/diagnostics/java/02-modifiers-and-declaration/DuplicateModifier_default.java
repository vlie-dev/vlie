//! verdict: javac 27.0.1.1 reject h=bc28e3381c069bee compiler.err.repeated.modifier@3:13
interface DuplicateDefault {
    default default void f() {}
//          ^^^^^^^ J02008 repeated-default-on-interface-method
}
