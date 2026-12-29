//! tests: J11003 local-record-unbound-method-ref
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6f20399e03ddd5bc
import java.util.Comparator;
import java.util.List;
class LocalRecordRef {
    void sort(List<String> items) {
        record Key(String id, long ts) {}
        List<Key> keys = items.stream().map(s -> new Key(s, 0L)).toList();
        keys.stream().sorted(Comparator.comparing(Key::id)).toList();
    }
}
