//! tests: J54006 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=d19efa6be2288dde
import java.util.Objects;

class ManualHashCombination {
    String name;
    int age;

    @Override
    public int hashCode() {
        int result = 1;
        result = 31 * result + Objects.hashCode(name);
        result = 31 * result + age;
        return result;
    }
}
