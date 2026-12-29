//! tests: J29002 captured-operand
//! expect: none
//! xlint: cast
//! verdict: javac 27.0.1.1 accept h=30cb4c0b7b4a6117
// javac compares a cast's type with its operand's captured type, so a cast
// of a wildcard-typed value, or of a member read through a wildcard
// receiver, is never redundant: a variable, a field, an invocation's result,
// a member typed by the receiver's variable and a field read through it.
import java.util.List;

class CapturedCasts {
    static class Box<T> {
        T value;

        T get() {
            return value;
        }

        List<T> list() {
            return null;
        }

        Box<? extends T> sub() {
            return null;
        }
    }

    List<?> field;

    List<?> make() {
        return null;
    }

    void run(List<?> l, Box<?> b, Box<? extends Number> numbers, Box<List<?>> lists) {
        Object local = (List<?>) l;
        Object read = (List<?>) field;
        Object made = (List<?>) make();
        Object member = (Object) b.get();
        Object bounded = (Number) numbers.get();
        Object nested = (List<?>) lists.get();
        Object list = (List<?>) b.list();
        Object sub = (Box<? extends Number>) numbers.sub();
        Object value = (Number) numbers.value;
    }

    <T1> List<T1> tuple(List<Box<? extends T1>> boxes) {
        return boxes.stream().map(t -> (T1) t.value).toList();
    }
}
