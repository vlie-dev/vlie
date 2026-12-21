class Loops {
    int sum_while(int n) { int s = 0; while (n > 0) { s += n; n--; } return s; }
    int sum_for(int n) { int s = 0; for (int i = 0; i < n; i++) s += i; return s; }
    int sum_for_each(int[] xs) { int s = 0; for (int x : xs) s += x; return s; }
}
