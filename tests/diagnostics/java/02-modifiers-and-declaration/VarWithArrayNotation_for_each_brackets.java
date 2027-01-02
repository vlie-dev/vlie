//! verdict: javac 27.0.1.1 reject h=0c729bd83e8e095e compiler.err.restricted.type.not.allowed.array@4:14
class ForEachVar {
    void f(int[][] xs) {
        for (var x[] : xs) {
//~^ J02003 for-each-brackets-after-name
        }
    }
}
