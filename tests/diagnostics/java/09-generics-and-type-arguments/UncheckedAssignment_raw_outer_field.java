//! tests: J09011 field-of-raw-outer
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=e726281754450842 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@15:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@23:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@25:45
import java.util.List;

class Out<T> {
    class Inn {
        List<T> items;
    }
}

@SuppressWarnings("rawtypes")
class TopSub extends Out {
    void run(Inn inn) {
        List<String> items = inn.items;
        //~^ J09011 field-of-raw-outer
    }
}

@SuppressWarnings("rawtypes")
class Calls {
    void run(Out.Inn inn, Out out) {
        List<String> items = inn.items;
        //~^ J09011 field-of-raw-outer
        List<String> created = out.new Inn().items;
        //~^ J09011 field-of-raw-outer
    }
}
