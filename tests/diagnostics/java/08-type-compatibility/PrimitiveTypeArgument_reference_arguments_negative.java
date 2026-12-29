//! tests: J08030 reference-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=abdd1f0fa694ca77
import java.util.List;

class Holders {
    List<int[]> rows;
    List<Integer> counts;
    List<? extends long[]> sizes;
}
