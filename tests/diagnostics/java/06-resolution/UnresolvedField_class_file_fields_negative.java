//! tests: J06006 class-file-fields-and-constants
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f1569a978c224164
import java.awt.Point;
import java.util.Comparator;

class Reader {
    void read(Point point, int[] values) {
        int x = point.x + point.y + values.length + Integer.MAX_VALUE;
        Comparator<String> order = String.CASE_INSENSITIVE_ORDER;
        Object out = System.out;
        Thread.State state = Thread.State.NEW;
        String separator = java.io.File.separator;
    }
}
