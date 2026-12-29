//! verdict: javac 27.0.1.1 reject h=209ef0fc8ed23073 compiler.err.expected@5:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:9 compiler.err.expected@9:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@9:16
// A name alone on a line takes the next line's type as its own name.
class Order {
    int total(int count) {
        int sum = count
//                     ^ J01001 incomplete-statement
        sum
//      ^ J06007
        String label = 1;
//            ^ J01001
//             ^ J06004
        return sum;
    }
}
