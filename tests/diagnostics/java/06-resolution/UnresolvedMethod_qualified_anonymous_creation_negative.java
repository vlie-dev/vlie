//! tests: J06005 qualified-anonymous-creation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=554bc8fd15c3e28f
class Owners {
    private static class From<K> {
        class To<V> {
            String type() {
                return "to";
            }
        }
    }

    private static class Red<A> {
        class Yellow<B> {
            Yellow(Red<B> other) {}

            String color() {
                return "yellow";
            }
        }
    }

    static String run(Red<String> red, Red<Integer> other) {
        String a = new From<Integer>().new To<String>() {}.type();
        String b = new From<Integer>() {}.new To<String>() {}.type();
        Red<String>.Yellow<Integer> yellow = red.new Yellow<Integer>(other) {};
        return a + b + yellow.color();
    }
}
