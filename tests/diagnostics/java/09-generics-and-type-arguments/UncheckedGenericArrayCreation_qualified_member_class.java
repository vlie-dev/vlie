//! tests: J09016 qualified-member-class
//! tests: J09011 raw-qualified-member-class
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=3a8c5618b74e9fe5 compiler.warn.unchecked.generic.array.creation@20:16 compiler.warn.unchecked.generic.array.creation@22:16 compiler.warn.unchecked.generic.array.creation@24:14 compiler.warn.unchecked.generic.array.creation@32:20 compiler.warn.unchecked.generic.array.creation@34:23 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@41:22
import java.util.List;

class Out<T> {
    class Mid {
        class In {
            List<T> f;
            @SuppressWarnings("unchecked")
            void w(T... ts) {}
        }
    }

    Mid.In fld;

    void body(Mid.In param, T t) {
        Mid.In local = new Mid().new In();
        local.w(t, t);
        //~^ J09016 qualified-member-class
        param.w(t, t);
        //~^ J09016 qualified-member-class
        fld.w(t, t);
        //~^ J09016 qualified-member-class
    }

    class Sib {
        Mid.In sibField;

        void s(Mid.In param, T t) {
            param.w(t, t);
            //~^ J09016 qualified-member-class
            sibField.w(t, t);
            //~^ J09016 qualified-member-class
        }
    }

    @SuppressWarnings("rawtypes")
    void raw(Out.Mid.In r) {
        List<T> a = r.f;
        //~^ J09011 raw-qualified-member-class
    }
}
