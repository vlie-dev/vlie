class TryCatch {
    int safe_div(int a, int b) { try { return a / b; } catch (Exception e) { return 0; } }
    int finally_block(int a) { try { return a; } finally { a = 0; } }
}
