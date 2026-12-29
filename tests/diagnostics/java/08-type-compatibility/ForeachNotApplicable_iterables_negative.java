//! tests: J08014 foreach-over-an-array-or-iterable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c4042662bd5abe6e
import java.util.List;
import java.util.Map;

class Report {
    <T extends Iterable<String>> void print(int[] numbers, List<String> lines, Map<String, Integer> counts, T items) {
        for (int n : numbers) {
        }
        for (String line : lines) {
        }
        for (Map.Entry<String, Integer> e : counts.entrySet()) {
        }
        for (String item : items) {
        }
        Iterable<Integer> custom = () -> List.of(1).iterator();
        for (int i : custom) {
        }
    }
}
