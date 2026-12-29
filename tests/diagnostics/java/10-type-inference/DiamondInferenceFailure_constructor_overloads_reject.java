//! verdict: javac 27.0.1.1 reject h=4c8405f861fb3016 compiler.err.cant.apply.diamond(compiler.misc.diamond,-)@23:22 compiler.err.cant.apply.diamond(compiler.misc.diamond,-)@25:24 compiler.err.cant.apply.diamond(compiler.misc.diamond,-)@27:29
import java.util.ArrayList;
import java.util.List;

class Boxes {
    static class Box<T extends Number> {
        Box(T value) {
        }

        <U> Box(T value, U tag) {
        }
    }

    static class Pair<T> {
        Pair(T first) {
        }

        Pair(T first, int size) {
        }
    }

    void make() {
        Box<?> box = new Box<>("");
        //~^ J10001 constructor-overloads-reject
        Pair<?> pair = new Pair<>(1, "");
        //~^ J10001 constructor-overloads-reject
        List<String> list = new ArrayList<>(5, 6);
        //~^ J10001 constructor-overloads-reject
    }
}
