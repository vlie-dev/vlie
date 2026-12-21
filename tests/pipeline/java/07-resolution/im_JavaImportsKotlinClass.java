// ===== file: lib/Formatter.kt =====
package com.example.lib

class Formatter {
    fun format(value: String): String = value.trim()
}

// ===== file: app/Report.java =====
package com.example.app;

import com.example.lib.Formatter;

class Report {
    Formatter formatter = new Formatter();
}
