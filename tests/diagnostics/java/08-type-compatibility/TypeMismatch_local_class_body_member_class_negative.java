//! tests: J08001 local-class-body-member-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9b70e0993097e8d1
import java.util.List;

class Out<T> {
    class In {
        T t;
    }
}

class Uses {
    <B> void local() {
        class Loc extends Out<String> {
            void q() {
                In x = new In();
                String s = x.t;
            }
        }
        class Gen<A> extends Out<List<A>> {
            void q() {
                In x = new In();
                List<A> s = x.t;
            }
        }
    }

    void anonymous() {
        Out<String> o = new Out<String>() {
            void r() {
                In y = new In();
                String s = y.t;
            }
        };
    }
}
