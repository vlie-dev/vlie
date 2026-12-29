//! verdict: javac 27.0.1.1 reject h=68a36377615dd7ee compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@5:22
import java.io.Serializable;

class FunctionalInterfaceWithoutAbstractMethodBinary {
    Serializable s = () -> {};
//                   ^ J08021 binary-marker-interface
}
