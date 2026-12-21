import java.util.List;
import java.util.stream.Collectors;

class C {
    void m(List<Integer> list) {
        list.stream().filter(x -> x > 0).collect(Collectors.toList());
    }
}
