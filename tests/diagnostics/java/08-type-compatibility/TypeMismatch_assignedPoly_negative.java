//! tests: J08001 assigned-poly-takes-the-variable-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fbfe6e407e5c4afb
import java.util.ArrayList;
import java.util.LinkedList;
import java.util.List;

class Bag {
    private ThreadLocal<List<Object>> field;

    void thisField(boolean weak) {
        this.field = ThreadLocal.withInitial(() -> weak ? new ArrayList<>(16) : new LinkedList<>());
    }

    void bareField() {
        field = ThreadLocal.withInitial(() -> new ArrayList<>(16));
    }

    void local() {
        List<Object> list;
        list = List.of();
    }
}
