//! enable: J54006
//! verdict: javac 27.0.1.1 accept h=494d166ae5a42541
import java.util.Objects;

class ManualHashCombination {
    String name;
    int age;
    String city;
    long id;

    @Override
    public int hashCode() {
        int result = 1; //~ J54006 hash-fold
        result = 31 * result + (name != null ? name.hashCode() : 0);
        result = 31 * result + age;
        result = 31 * result + Objects.hashCode(city);
        result = 31 * result + Long.hashCode(id);
        return result;
    }

    static class First {
        String a;
        String b;

        @Override
        public int hashCode() {
            int result = a == null ? 0 : a.hashCode(); //~ J54006 hash-fold
            result = result * 31 + b.hashCode();
            return result;
        }
    }
}
