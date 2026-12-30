//! tests: J09012 cast-to-uncheckable-parameterized-type
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a29f8f07c08df895 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@9:45 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@11:49
import java.util.List;

class Casts {
    @SuppressWarnings("rawtypes")
    void run(Object value, List raw) {
        List<String> names = (List<String>) value;
        //~^ J09012 cast-to-uncheckable-parameterized-type
        List<Integer> numbers = (List<Integer>) raw;
        //~^ J09012 cast-to-uncheckable-parameterized-type
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    void suppressed(Object value, List raw) {
        List<String> names = (List<String>) value;
        List<Integer> numbers = (List<Integer>) raw;
    }
}
