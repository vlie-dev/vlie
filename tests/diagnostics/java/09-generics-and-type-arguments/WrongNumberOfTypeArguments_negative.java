//! tests: J09004 raw-use
//! tests: J09004 diamond
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f7b9e6d5cdddc50e
import java.util.ArrayList;
import java.util.List;
class T { @SuppressWarnings("rawtypes") List raw; List<String> d = new ArrayList<>(); }
