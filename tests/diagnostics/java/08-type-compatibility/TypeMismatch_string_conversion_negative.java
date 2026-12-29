//! tests: J08001 string-conversion
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fd21b66c9c88e19d
class Strings {
    String all(int i, char c, Object o, int[] a) {
        String s = "a" + i + c + o + a + null;
        s += i;
        s += o;
        String t = null + "x";
        String u = 1 + 2 + "x";
        Object v = 'a' + 'b' + "c";
        return s + t + u + v;
    }
}
