/* a macro after a parameter's declarator is an attribute of the parameter */
#define __stored_key __attribute__((unused))

void take(const char *first, void *key __stored_key, int count);
