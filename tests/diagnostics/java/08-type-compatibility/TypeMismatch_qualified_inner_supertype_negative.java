//! tests: J08001 qualified-inner-supertype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8ec911bd057a57b4
import java.util.List;

class Out<T> {
    class A {
        T v;
        List<T> lv;
    }
}

class Sub extends Out<Long>.A {
    Sub(Out<Long> o) {
        o.super();
    }

    void bare() {
        Long a = v;
        Long b = this.v;
        List<Long> c = lv;
    }
}

class Gen<X> extends Out<List<X>>.A {
    Gen(Out<List<X>> o) {
        o.super();
    }

    void bare() {
        List<X> a = v;
        List<List<X>> b = this.lv;
    }
}

class User {
    void run(Sub s, Gen<String> g) {
        Long a = s.v;
        List<Long> b = s.lv;
        List<String> c = g.v;
        List<List<String>> d = g.lv;
    }
}
