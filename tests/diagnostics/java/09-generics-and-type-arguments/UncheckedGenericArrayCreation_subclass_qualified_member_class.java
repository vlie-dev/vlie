//! tests: J09016 subclass-qualified-member-class
//! tests: J09011 raw-subclass-qualified-member-class
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=88f15d2275ed4aa8 compiler.warn.unchecked.generic.array.creation@30:12 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@37:27
import java.util.List;

class Out<T> {
    class Mid {
        class In {
            List<T> f;
            @SuppressWarnings("unchecked")
            void w(T... ts) {}
        }
    }
}

class Sub extends Out<String> {}

class Wrap<A> extends Out<List<A>> {}

class Swap<A, B> extends Out<B> {}

@SuppressWarnings("rawtypes")
class RawSub extends Out {}

class User {
    void run(Sub.Mid.In s, Wrap<String>.Mid.In w, Swap<List<String>, String>.Mid.In x,
            String str, List<String> l) {
        s.w(str, str);
        w.w(l, l);
        //~^ J09016 subclass-qualified-member-class
        x.w(str, str);
    }

    @SuppressWarnings("rawtypes")
    void raw(RawSub.Mid.In r) {
        List<String> a = r.f;
        //~^ J09011 raw-subclass-qualified-member-class
    }
}
