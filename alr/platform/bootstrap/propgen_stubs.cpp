#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <string>
namespace android::base {
std::string StringPrintf(const char* fmt, ...) {
  char buf[8192];
  va_list ap; va_start(ap, fmt); vsnprintf(buf, sizeof buf, fmt, ap); va_end(ap);
  return std::string(buf);
}
}
extern "C" const char* posix_strerror_r(int err, char* buf, size_t len) {
  if (buf == nullptr || len == 0) return "";
  snprintf(buf, len, "%s", strerror(err));
  return buf;
}
