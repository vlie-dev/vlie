//! tests: J09011 field-of-raw-supertype
//! xlint: unchecked
//! verdict: javac 25.0.5 accept h=0f61d53241188672 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@15:38
import java.util.List;

class Settings<T> {
    List<T> items;
}

@SuppressWarnings("rawtypes")
class RawSettings extends Settings {}

class Calls {
    void run(RawSettings settings) {
        List<String> items = settings.items;
        //~^ J09011 field-of-raw-supertype
    }
}
