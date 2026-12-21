// ===== file: m/com/example/internal/Internal.java =====
package com.example.internal;

public class Internal {}
// ===== file: m/module-info.java =====
module m { exports com.example.internal to com.example.impl, com.example.test; }
