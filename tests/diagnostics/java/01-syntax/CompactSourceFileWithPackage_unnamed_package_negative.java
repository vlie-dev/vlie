//! tests: J01095 compact-source-file-without-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=22bd88c157f711b1
// ===== file: Main.java =====
import java.util.List;

void main() {
    List<String> names = List.of("a");
    System.out.println(names);
}
