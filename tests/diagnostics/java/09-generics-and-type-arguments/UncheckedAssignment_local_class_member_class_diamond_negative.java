//! tests: J09011 local-class-member-class
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=fce8a6515ef05599
import java.util.List;

class Out<T> {
    class In {
        List<T> f;
    }

    void r() {}
}

class Uses {
    void anonymous() {
        Out<String> o = new Out<>() {
            @Override
            void r() {
                In y = new In();
                List<String> l = y.f;
            }
        };
    }

    void local() {
        class Loc<X> extends Out<X> {}
        Loc<String> g = new Loc<>();
        List<String> l = g.new In().f;
    }
}
