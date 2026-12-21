// ===== file: util/StringUtils.java =====
package util;

public class StringUtils {
    public static String trim(String s) { return s.trim(); }
}

// ===== file: extra/StringUtils.java =====
package extra;

public class StringUtils {
    public static String trim(String s) { return s; }
}

// ===== file: DuplicateStaticSingleImport_MemberAfterMember.java =====
package com.example;

import static util.StringUtils.trim;
import static extra.StringUtils.trim;

class UseTrim {
    String s = trim("hello");
}
