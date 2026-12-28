// M0 experiment: the same panels and editor text built with Qt Widgets (CPU drawing).
#include <QtWidgets>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <dirent.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <algorithm>
#include <fstream>
#include <map>
#include <sstream>
using Clock = std::chrono::steady_clock;
static double ms(Clock::time_point a) { return std::chrono::duration<double, std::milli>(Clock::now() - a).count(); }

struct Doc {
    const char *p; size_t len; std::vector<size_t> index{0}; std::map<size_t, QString> edits;
    explicit Doc(const char *path) {
        int fd = open(path, O_RDONLY); struct stat st; fstat(fd, &st); len = st.st_size;
        p = (const char *)mmap(nullptr, len, PROT_READ, MAP_SHARED, fd, 0);
        size_t n = 0;
        for (const char *q = p; (q = (const char *)memchr(q, '\n', p + len - q)); ++q)
            if (++n % 256 == 0) index.push_back(q - p + 1);
        madvise((void *)p, len, MADV_DONTNEED);
    }
    QString line(size_t n) {
        auto e = edits.find(n); if (e != edits.end()) return e->second;
        const char *q = p + index[n / 256];
        for (size_t i = 0; i < n % 256; ++i) q = (const char *)memchr(q, '\n', p + len - q) + 1;
        const char *end = (const char *)memchr(q, '\n', p + len - q);
        return QString::fromUtf8(q, end - q).replace('\t', "    ");
    }
};
static double cpuMs() {
    double ns = 0; DIR *d = opendir("/proc/self/task");
    while (dirent *e = readdir(d)) { std::ifstream f(std::string("/proc/self/task/") + e->d_name + "/schedstat"); double v; if (f >> v) ns += v; }
    closedir(d); return ns / 1e6;
}
static double memMb(const char *key) {
    std::ifstream f("/proc/self/smaps_rollup"); std::string l;
    while (std::getline(f, l)) if (l.rfind(key, 0) == 0) { std::istringstream s(l.substr(strlen(key))); double v; s >> v; return v / 1024; }
    return 0;
}
struct Phase { const char *name; int steps, gap; };
static const Phase plan[] = {{"Settle", 1, 1500}, {"Still", 1, 5000}, {"HardBlink", 10, 500}, {"SmoothBlink", 150, 33}, {"Type", 200, 25}, {"Scroll", 300, 16}};

class Editor : public QWidget {
public:
    Doc doc; std::map<int, std::unique_ptr<QTextLayout>> shaped; int scroll = 0, line = 12, col = 4; double alpha = 1;
    int phase = 0, step = 0; double cpu = cpuMs(); Clock::time_point wall = Clock::now(), began; std::vector<double> frames; bool shown = false; QTimer timer;
    Editor(const char *path, Clock::time_point b) : doc(path), began(b) {
        setFont(QFont("DejaVu Sans Mono")); QFont f = font(); f.setPixelSize(14); setFont(f); setAttribute(Qt::WA_OpaquePaintEvent);
        timer.setTimerType(Qt::PreciseTimer); connect(&timer, &QTimer::timeout, this, [this] { tick(); });
    }
    QTextLayout &shape(int n) {
        auto &l = shaped[n];
        if (!l) { l = std::make_unique<QTextLayout>(doc.line(n), font()); l->beginLayout(); l->createLine().setLineWidth(1e6); l->endLayout(); }
        return *l;
    }
    QRect cursor() { double x = 70 + shape(line).lineAt(0).cursorToX(col); return QRect(int(x), line * 20 - scroll, 2, 20); }
    void paintEvent(QPaintEvent *e) override {
        auto t = Clock::now(); QPainter p(this); QRect r = e->rect(); p.fillRect(r, QColor(0x1e2127));
        int a = (scroll + r.top()) / 20, b = (scroll + r.bottom()) / 20;
        for (int n = a; n <= b; ++n) {
            int y = n * 20 - scroll;
            p.setPen(QColor(0x6b7280)); p.drawText(QRect(4, y, 56, 20), Qt::AlignRight | Qt::AlignVCenter, QString::number(n + 1));
            p.setPen(QColor(0xd7dae0)); shape(n).draw(&p, QPointF(70, y));
        }
        QColor c(0xffb454); c.setAlphaF(alpha); if (line >= a && line <= b) p.fillRect(cursor(), c);
        for (auto i = shaped.begin(); i != shaped.end();) i = (i->first + 8 < a - 40 || i->first > b + 80) && i->first != line ? shaped.erase(i) : std::next(i);
        frames.push_back(ms(t));
        if (!shown) { shown = true; printf("start_to_first_paint=%.0fms\n", ms(began)); if (getenv("SCRIPT")) timer.start(plan[0].gap); }
    }
    void tick() {
        ++step; const Phase &ph = plan[phase];
        switch (phase) {
        case 2: alpha = step % 2; update(cursor()); break;
        case 3: { double w = .5 + .5 * cos(fmod(step * 33 / 1100.0, 1) * 2 * M_PI); alpha = w * w * (3 - 2 * w); update(cursor()); break; }
        case 4: { alpha = 1; QString s = doc.line(line); s.insert(col, QChar('a' + step % 26)); doc.edits[line] = s; shaped.erase(line); col = (col + 1) % 100; update(0, line * 20 - scroll, width(), 20); break; }
        case 5: scroll += 57; update(); break;
        }
        if (step >= ph.steps) {
            double c = cpuMs() - cpu, w = ms(wall); std::sort(frames.begin(), frames.end());
            printf("%s: cpu=%.2f%% cpu_ms_per_step=%.2f step_every=%.1fms(planned %d) draws=%zu draw_p95_ms=%.2f pss=%.1fMB private_dirty=%.1fMB\n", ph.name, c / w * 100, c / ph.steps, w / ph.steps, ph.gap,
                   frames.size(), frames.empty() ? 0 : frames[(frames.size() - 1) * 95 / 100], memMb("Pss:"), memMb("Private_Dirty:"));
            fflush(stdout); frames.clear(); step = 0; if (++phase == 6) { qApp->quit(); return; }
            timer.setInterval(plan[phase].gap); cpu = cpuMs(); wall = Clock::now();
        }
    }
};
int main(int argc, char **argv) {
    auto began = Clock::now(); QApplication app(argc, argv); QMainWindow w; w.setWindowTitle("M0 qt");
    auto *root = new QWidget; auto *v = new QVBoxLayout(root); v->setContentsMargins(0, 0, 0, 0); v->setSpacing(0);
    auto *bar = new QHBoxLayout; for (auto t : {"File", "Edit", "Run"}) bar->addWidget(new QPushButton(t));
    auto *s = new QLineEdit; s->setPlaceholderText("Search files and commands"); bar->addWidget(s); v->addLayout(bar);
    auto *mid = new QHBoxLayout; auto *list = new QListWidget; list->setFixedWidth(240);
    for (int i = 1; i < 200; ++i) list->addItem(QString("module_%1.py").arg(i));
    auto *ed = new Editor(argv[1], began); mid->addWidget(list); mid->addWidget(ed, 1); v->addLayout(mid, 1); v->addWidget(new QLabel("Ready"));
    w.setCentralWidget(root); w.resize(1366, 768); w.show(); ed->setFocus(); return app.exec();
}
