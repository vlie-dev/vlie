//! tests: J54006 other-hash-shape
//! tests: J54006 anonymous-class
//! expect: none
//! enable: J54006
//! verdict: javac 27.0.1.1 accept h=ebd2cb27d54cdb38
import java.util.Arrays;
import java.util.Objects;

class ManualHashCombination_negative {
    String name;
    int age;
    String[] tags;
    long id;
    int cached;

    static class Arrays1 {
        String name;
        String[] tags;

        @Override
        public int hashCode() {
            // The contents of an array are hashed by Arrays.hashCode, which
            // Objects.hash does not do.
            int result = 1;
            result = 31 * result + Objects.hashCode(name);
            result = 31 * result + Arrays.hashCode(tags);
            return result;
        }
    }

    static class Bits {
        long id;
        String name;

        @Override
        public int hashCode() {
            int result = 1;
            result = 31 * result + (int) (id ^ (id >>> 32));
            result = 31 * result + Objects.hashCode(name);
            return result;
        }
    }

    static class Cached {
        String name;
        int age;
        private int hash;

        @Override
        public int hashCode() {
            int h = hash;
            if (h == 0) {
                h = 31 * h + Objects.hashCode(name);
                h = 31 * h + age;
                hash = h;
            }
            return h;
        }
    }

    static class Single {
        String name;

        @Override
        public int hashCode() {
            int result = 1;
            result = 31 * result + Objects.hashCode(name);
            return result;
        }
    }

    static class Multiplier {
        String name;
        int age;

        @Override
        public int hashCode() {
            int result = 17;
            result = 37 * result + Objects.hashCode(name);
            result = 37 * result + age;
            return result;
        }
    }

    static class Parameter {
        String name;
        int age;

        public int hashCode(Object other) {
            int result = 1;
            result = 31 * result + Objects.hashCode(name);
            result = 31 * result + age;
            return result;
        }
    }

    static class Local {
        @Override
        public int hashCode() {
            // Locals are no fields.
            String a = "a";
            String b = "b";
            int result = 1;
            result = 31 * result + a.hashCode();
            result = 31 * result + b.hashCode();
            return result;
        }
    }

    static class Direct {
        String name;
        int age;

        @Override
        public int hashCode() {
            return Objects.hash(name, age);
        }
    }

    static class Extra {
        String name;
        int age;

        @Override
        public int hashCode() {
            int result = 1;
            result = 31 * result + Objects.hashCode(name);
            result = 31 * result + age;
            result ^= 7;
            return result;
        }
    }

    Object anonymous() {
        return new Object() {
            @Override
            public int hashCode() {
                int result = 1;
                result = 31 * result + (name != null ? name.hashCode() : 0);
                result = 31 * result + age;
                return result;
            }
        };
    }
}
