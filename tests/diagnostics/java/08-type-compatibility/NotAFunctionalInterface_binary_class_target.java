//! verdict: javac 27.0.1.1 reject h=a163b8cd5f305072 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf,-)@3:16
class NotAFunctionalInterfaceBinary {
    String s = () -> {};
//             ^ J08020 binary-class-target
}
