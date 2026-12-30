/*
 * strcasecmp and strncasecmp for Android on x86_64, as POSIX describes them:
 * the result is as if both strings were folded to lower case and then
 * compared byte by byte as unsigned char. Only A to Z have another case, as
 * in the C locale, the one Android has.
 *
 * Android's own on x86_64 compares the bytes as signed, so that a letter
 * beyond ASCII comes before the end of a string and before every other
 * letter. libgit2 sorts names by its own rule and compares them by this one,
 * and took an unchanged file for deleted and new (ARCHITECTURE §7.9).
 *
 * Hidden: they are for the code that is linked with them and nobody else.
 */
#include <stddef.h>

#define HIDDEN __attribute__((visibility("hidden")))

static int folded(char c)
{
	unsigned char byte = (unsigned char)c;

	return byte >= 'A' && byte <= 'Z' ? byte - 'A' + 'a' : byte;
}

HIDDEN int strncasecmp(const char *a, const char *b, size_t most)
{
	for (; most > 0; a++, b++, most--) {
		int apart = folded(*a) - folded(*b);

		if (apart != 0 || *a == '\0')
			return apart;
	}
	return 0;
}

HIDDEN int strcasecmp(const char *a, const char *b)
{
	return strncasecmp(a, b, (size_t)-1);
}
