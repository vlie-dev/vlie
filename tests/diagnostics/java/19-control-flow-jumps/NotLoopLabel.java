//! verdict: javac 27.0.1.1 reject h=329f7a01ea3e34ba compiler.err.not.loop.label@7:21 compiler.err.not.loop.label@13:28 compiler.err.not.loop.label@18:28
class Foo {
    void f(int[] values, int x) {
        label: {
            for (int v : values) {
                if (v == 2)
                    continue label;
//                  ^^^^^^^^^^^^^^^ J19009 continue-to-labeled-block
            }
        }
        sw: switch (x) {
            case 0:
                for (;;) { continue sw; }
//                         ^^^^^^^^^^^^ J19009 continue-to-labeled-block
            default:
        }
        cond: if (x > 0) {
            while (true) { continue cond; }
//                         ^^^^^^^^^^^^^^ J19009 continue-to-labeled-block
        }
    }
}
