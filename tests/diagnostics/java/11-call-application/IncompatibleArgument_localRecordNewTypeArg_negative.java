//! tests: J11003 local-record-as-new-type-arg
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f293e0b9fb37c836
import java.util.ArrayList;
import java.util.List;
class OuterResult {}
class LocalRecordTypeArg {
    void run() {
        record OuterResult(int id) {}
        List<OuterResult> list = new ArrayList<OuterResult>();
        list.add(new OuterResult(1));
        int x = list.get(0).id();
        if (x == 0) {}
    }
}
