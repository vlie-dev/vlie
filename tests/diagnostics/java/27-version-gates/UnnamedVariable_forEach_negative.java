//! tests: J27012 unnamed-for-each-variable
//! expect: none
//! verdict: javac 25.0.5 accept h=db6d4db49fc150a9
import java.util.List;
class UnnamedForEach {
    int count(List<String> items) {
        int n = 0;
        for (String _ : items) {
            n++;
        }
        return n;
    }
}
