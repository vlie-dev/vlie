//! tests: J06005 method-found-on-record-superclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7486383edc129edf
// Condition: a record class's superclass is `java.lang.Record` (JLS 8.10),
// so `hashCode()`, `equals(Object)` and `getClass()` called on a record
// find the methods it inherits.
import java.util.concurrent.TimeUnit;

record Timed<T>(T value, long time, TimeUnit unit) {
    public long time(TimeUnit unit) {
        return 0;
    }

    @Override
    public String toString() {
        return "";
    }
}

class Use {
    int hash(Timed<Integer> t) {
        return t.hashCode();
    }

    boolean same(Timed<Integer> t, Object o) {
        return t.equals(o);
    }

    Class<?> type(Timed<Integer> t) {
        return t.getClass();
    }
}
