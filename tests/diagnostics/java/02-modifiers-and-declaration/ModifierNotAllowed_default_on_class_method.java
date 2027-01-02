//! verdict: javac 27.0.1.1 reject h=47a719412ea974fc compiler.err.mod.not.allowed.here@3:18
class DefaultOnClassMethod {
    default void f() {}
//  ^^^^^^^ J02010 default-on-class-method
}
