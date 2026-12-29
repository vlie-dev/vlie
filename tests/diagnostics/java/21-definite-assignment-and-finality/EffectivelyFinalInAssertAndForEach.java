//! verdict: javac 27.0.1.1 reject h=aa7dae1217afc9db compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@9:52 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@14:47
import java.util.List;
import java.util.stream.IntStream;

class Use {
    void inAssert() {
        int x = 0;
        x++;
        assert IntStream.range(0, 1).allMatch(i -> x > i); //~ J21007
    }
    void inForEach(List<Integer> values) {
        int x = 0;
        x++;
        for (int v : values.stream().map(i -> x + i).toList()) { //~ J21007
            System.out.println(v);
        }
    }
}
