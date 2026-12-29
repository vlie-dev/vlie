//! tests: J09011 qualified-member-class
//! tests: J09017 qualified-member-class
//! tests: J08001 qualified-member-class-of-parameterized-outer
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=b2970560e305ef4b
import java.util.ArrayList;
import java.util.List;

class Out<T> {
    class Mid {
        class In extends ArrayList<T> {
            List<T> f;
            T val;
            T get() { return val; }
        }
    }

    Mid.In fld;

    void take(List<T> l) {}

    void body(Mid.In param) {
        Mid.In local = new Mid().new In();
        List<T> a = local.f;
        take(local);
        T b = local.val;
        T c = local.get();
        List<T> d = param.f;
        take(param);
        T e = param.val;
        List<T> g = fld.f;
        take(fld);
        T h = fld.val;
    }

    class Sib {
        Mid.In sibField;

        void s(Mid.In param) {
            Mid.In local = param;
            List<T> a = local.f;
            take(local);
            T b = local.val;
            List<T> c = param.f;
            take(param);
            List<T> d = sibField.f;
            take(sibField);
            T e = sibField.get();
        }
    }
}

class User {
    void run(Out<String> o, Out<String>.Sib sib) {
        List<String> a = o.fld.f;
        o.take(o.fld);
        String b = o.fld.val;
        String c = o.fld.get();
        List<String> d = sib.sibField.f;
        o.take(sib.sibField);
        String e = sib.sibField.val;
    }
}
