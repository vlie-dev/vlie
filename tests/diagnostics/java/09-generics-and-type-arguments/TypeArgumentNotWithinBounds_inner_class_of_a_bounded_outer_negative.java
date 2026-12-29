//! tests: J09003 inner-class-of-a-bounded-outer
//! expect: none
//! verdict: javac 27.0.1.1 accept h=10bbc4c019045787
import java.util.List;

class Multiset<E extends Enum<E>> {
    abstract class Itr<T> {
        abstract T output(int index);
    }

    Itr<List<E>> entries() {
        return new Itr<List<E>>() {
            List<E> output(int index) {
                return null;
            }
        };
    }

    Itr<String> names() {
        return new Itr<String>() {
            String output(int index) {
                return "";
            }
        };
    }
}
