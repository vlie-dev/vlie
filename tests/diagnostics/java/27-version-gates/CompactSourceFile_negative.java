//! tests: J27010 compact-source-file-at-release-25
//! expect: none
//! verdict: javac 27.0.1.1 accept h=72ae3ec646108006
// ===== file: Main.java =====
int count = 0;

void main() {
    List<String> names = List.of("a");
    count = names.size();
}
