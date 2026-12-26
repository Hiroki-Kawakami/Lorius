/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#ifdef LINKTEST_DLL
__declspec(dllexport)
#endif
unsigned linktest_count_words(const char *text)
{
    unsigned words = 0;
    int inside = 0;

    for (; *text; text++) {
        int space = *text == ' ' || *text == '\n' || *text == '\r' || *text == '\t';
        if (!space && !inside)
            words++;
        inside = !space;
    }
    return words;
}
