//! tests: J09011 diamond-creation
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=3d9b091b73811c51
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

class Holder {
    AtomicReference<String> ref;
    List<String> names;

    void run() {
        this.ref = new AtomicReference<>();
        List<String> local = new ArrayList<>();
        names = new ArrayList<>();
        local = new ArrayList<>();
    }
}
