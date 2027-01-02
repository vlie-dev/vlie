//! tests: J43006 qualified-and-parenthesized-reads
//! enable: J43006
//! verdict: javac 27.0.1.1 accept h=eddfaf5d107f9bd7
import java.util.ArrayList;
import java.util.List;
class Reader {
    static final List<String> ITEMS = new ArrayList<>();
    //~^ J43006 qualified-and-parenthesized-reads
    void read() {
        for (String item : Reader.ITEMS) {}
    }
}
