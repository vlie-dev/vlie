//! tests: J14012 canonical-record-ctor-nested-type-arg
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56204c33a7e3e1e5
import java.util.Map;
interface OuterResult {
    interface Item {}
}
record Snapshot(Map<String, OuterResult.Item> items) implements OuterResult {
    Snapshot(Map<String, Item> items) {
        this.items = items;
    }
}
