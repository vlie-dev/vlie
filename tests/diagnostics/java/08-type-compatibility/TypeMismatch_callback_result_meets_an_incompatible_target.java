//! tests: J08001 callback-result-meets-an-incompatible-target
//! verdict: javac 27.0.1.1 reject h=ec2cd6924d5c68cb compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@11:33 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@12:32 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@13:39
import java.util.stream.Stream;

class Probe {
    static Stream<String> split(String line) {
        return null;
    }

    void use(Stream<String> lines) {
        int flat = lines.flatMap(line -> split(line)); //~ J08001 callback-result-meets-an-incompatible-target
        int counted = lines.map(line -> 1); //~ J08001 callback-result-meets-an-incompatible-target
        int referenced = lines.flatMap(Probe::split); //~ J08001 callback-result-meets-an-incompatible-target
    }
}
