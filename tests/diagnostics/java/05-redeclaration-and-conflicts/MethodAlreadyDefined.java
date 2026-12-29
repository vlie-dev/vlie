//! verdict: javac 27.0.1.1 reject h=8273862538cd09ab compiler.err.already.defined(-,kindname.method)@7:9 compiler.err.name.clash.same.erasure@11:10
import java.util.List;

class Methods {
    void run(int n) {}

    int run(int m) { return m; }
//      ^ J05007 same-parameter-types-other-names-and-return
    void each(List<String> names) {}

    void each(List<Integer> numbers) {}
//       ^ J13009
}
