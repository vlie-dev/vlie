//! tests: J09011 subclass-qualified-member-class
//! tests: J09017 subclass-qualified-member-class
//! tests: J08001 subclass-qualified-member-class
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=f247dfec73f3a0ca
import java.util.ArrayList;
import java.util.List;

class Out<T> {
    class Mid {
        class In extends ArrayList<T> {
            List<T> f;
            T val;
        }
    }
}

class Sub extends Out<String> {
    void take(List<String> l) {}

    void inBody(Sub.Mid.In q, Mid.In bare) {
        List<String> a = q.f;
        String b = q.val;
        take(q);
        List<String> c = bare.f;
        String d = bare.val;
    }
}

class Wrap<A> extends Out<List<A>> {}

class Swap<A, B> extends Out<B> {}

class User {
    void takeStrings(List<String> l) {}

    void takeLists(List<List<String>> l) {}

    void run(Sub.Mid.In s, Wrap<String>.Mid.In w, Swap<Integer, String>.Mid.In x) {
        List<String> a = s.f;
        String b = s.val;
        takeStrings(s);
        List<String> c = w.val;
        List<List<String>> d = w.f;
        takeLists(w);
        String e = x.val;
        List<String> g = x.f;
        takeStrings(x);
    }
}
