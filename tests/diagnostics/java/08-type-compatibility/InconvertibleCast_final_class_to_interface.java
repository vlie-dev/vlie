//! verdict: javac 25.0.5 reject h=21af0c29e03d6cf2 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:35 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:42
import java.util.List;

class Casts {
    void run(String text) {
        Object a = (List<String>) text;
        //~^ J08007 final-class-to-interface
        Object b = (Comparable<Integer>) text;
        //~^ J08007 final-class-to-interface
    }
}
