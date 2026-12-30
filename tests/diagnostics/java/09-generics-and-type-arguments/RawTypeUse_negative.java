//! tests: J09010 raw-spelling-javac-accepts
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=bd646d95071bf000
import java.util.ArrayList;
import java.util.List;

class Checks {
    void run(Object o) {
        Object type = List.class;
        boolean is = o instanceof List;
        Object cast = (List) o;
        List<?> any = null;
        Object made = new ArrayList<>();
        String plain = "x";
    }
}
