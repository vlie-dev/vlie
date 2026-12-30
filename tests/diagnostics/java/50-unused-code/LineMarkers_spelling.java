//! tests: J50001 line-markers
//! tests: J50002 line-markers
//! enable: J50002
//! varies: markers of another spelling, in a string and in a block comment, a range opened twice and one never closed
//! verdict: javac 27.0.1.1 accept h=04d8745b8554f87f
import java.util.List; // NOPMDextra
//~^ J50001
import java.util.Map; // nopmd
//~^ J50001
import java.util.Set; /* // NOSONAR */
//~^ J50001
// CHECKSTYLE:OFF
// CHECKSTYLE:OFF
import java.util.Queue;
// CHECKSTYLE:ON
import java.util.Deque; //~ J50001
// CHECKSTYLE:OFF
import java.util.Vector;

class LineMarkers {
    void example() {
        System.out.println("// NOPMD"); int a = 1;
        //~^ J50002
        System.out.println("NOPMD"); int b = 2; // NOPMD
    }
}
