//! tests: J09013 generic-method-through-raw-receiver
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=fa074f5b5720990c compiler.warn.unchecked.call.mbr.of.raw.type@9:16
import java.util.List;

class Calls {
    @SuppressWarnings("rawtypes")
    void run(List raw) {
        raw.add("x");
        //~^ J09013 generic-method-through-raw-receiver
    }
}
