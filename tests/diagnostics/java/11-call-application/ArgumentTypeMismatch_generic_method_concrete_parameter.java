//! verdict: javac 27.0.1.1 reject h=1c652ae916e059ed compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@15:18
import java.util.List;

class Lookup {
    <X extends Number> List<X> byName(String name) {
        return null;
    }

    <T> void put(T value, String key) {
    }

    void run() {
        this.byName(1);
        //~^ J11003 generic-method-concrete-parameter
        put("v", 2);
        //~^ J11003 generic-method-concrete-parameter
    }
}
