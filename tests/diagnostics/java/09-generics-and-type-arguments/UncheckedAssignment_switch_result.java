//! tests: J09011 switch-result
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=ee47872a81fb18de compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@11:23 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@18:27 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@28:23 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@35:27 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@39:36
import java.util.List;
import java.util.function.Supplier;

class Holder {
    @SuppressWarnings("rawtypes")
    void run(int k, List raw, List<String> s) {
        List<String> a = switch (k) {
            case 1 -> raw;
            //~^ J09011 switch-result
            default -> s;
        };
        List<String> b = switch (k) {
            case 1 -> {
                if (s.isEmpty()) {
                    yield raw;
                    //~^ J09011 switch-result
                }
                yield s;
            }
            default -> s;
        };
        List<String> c;
        c = switch (k) {
            case 1:
                yield raw;
                //~^ J09011 switch-result
            default:
                yield s;
        };
        List<String> d = switch (k) {
            case 1 -> switch (k + 1) {
                case 2 -> raw;
                //~^ J09011 switch-result
                default -> s;
            };
            default -> k > 2 ? s : raw;
            //~^ J09011 switch-result
        };
        List<String> e = switch (k) {
            case 1 -> {
                Supplier<List> sup = () -> raw;
                yield s;
            }
            default -> throw new IllegalStateException();
        };
    }
}
