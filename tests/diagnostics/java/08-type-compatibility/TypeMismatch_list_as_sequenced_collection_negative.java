//! tests: J08001 list-as-sequenced-collection
//! expect: none
//! release: 21
//! verdict: javac 27.0.1.1 accept h=79cda9610949d67e
import java.util.List;
import java.util.SequencedCollection;

class Use {
    static <T> SequencedCollection<T> asSequence(List<T> values) {
        return values;
    }
}
