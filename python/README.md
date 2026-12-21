# rconcretedwg

Модуль для чтения и создания DWG из Python. В готовый пакет входят парсер и средства записи на Rust. Для работы не требуется установленный AutoCAD.

## Установка в Windows

Для **Windows x64** и стандартного **CPython 3.10+ (64 бита)** доступен [готовый Python-модуль](https://github.com/NikitaTsybin/rconcrete-dwg/releases/download/v0.3.1/rconcretedwg-0.3.1-cp310-abi3-win_amd64.whl). Чтобы установить его без компиляции, выполните в PowerShell

```powershell
python -m pip install --upgrade "https://github.com/NikitaTsybin/rconcrete-dwg/releases/download/v0.3.1/rconcretedwg-0.3.1-cp310-abi3-win_amd64.whl"
```

Для установки без доступа к сети скачайте файл заранее. Перейдите в папку с ним и выполните

```powershell
python -m pip install ".\rconcretedwg-0.3.1-cp310-abi3-win_amd64.whl"
```

Проверить установку можно командой `python -c "import rconcretedwg"`. Если модуль доступен, команда завершится без вывода.

## Запись

### Новый чертёж

```python
from pathlib import Path
import rconcretedwg as rdwg

plan = rdwg.Writer()
plan.add_polyline(
    [(0, 0), (6000, 0), (6000, 4000), (0, 4000)],
    closed=True, layer="Плита", color=3, elevation=3000,
)
plan.add_polyline(
    [(2500, 2000), (3500, 2000)],
    closed=True, bulges=[1, 1], layer="Отверстия", color=1, elevation=3000,
)
plan.write(Path("План.dwg"))
data = plan.to_bytes()  # тот же чертёж в памяти
print(len(rdwg.read_bytes(data).polyline_contours()))  # 2
```

Формат записи — DWG R2000 (AC1015). `Writer` создаёт новый чертёж с полилиниями LWPOLYLINE в пространстве модели. Все координаты в миллиметрах. [Готовый пример](https://github.com/NikitaTsybin/rconcrete-dwg/blob/v0.3.1/python/examples/write_dwg.py) показывает также открытую полилинию с дугой.

| Параметр `add_polyline` | Что передать |
|---|---|
| `vertices` | Минимум две пары (X, Y). Для отрезка достаточно двух точек. |
| `closed=False` | При `True` последняя вершина соединяется с первой. Первую точку повторять не нужно. |
| `layer="0"`, `color=7` | Имя слоя в Windows-1251 и индекс цвета ACI от 1 до 255. Для одного слоя указывайте одинаковые имя и цвет. У слоя 0 цвет 7. |
| `elevation=0.0` | Общая отметка Z полилинии. |
| `bulges=None` | Для прямых участков можно опустить. Иначе задайте по числу сегментов списком из N−1 значений для открытой полилинии и N для замкнутой. |

Каждое значение `bulge` задаёт участок от текущей вершины до следующей. Ноль означает прямую, 1 — полуокружность против часовой стрелки, −1 — по часовой. Для произвольного угла в радианах используйте `math.tan(angle / 4)`. Две полуокружности в примере образуют отдельный замкнутый контур отверстия.

`write(path)` создаёт новый файл. Если путь занят, возникает `FileExistsError`. Ошибки геометрии и формата вызывают `rdwg.DwgError`. Лимиты на чертёж составляют 200 000 полилиний, 1 000 000 вершин и 64 МиБ. Пересохранение произвольного документа `Drawing` со всеми исходными объектами, стилями и служебными данными пока не поддерживается.

### Чертёж для внешнего редактора FEM

```python
from pathlib import Path
import rconcretedwg as rdwg

src = Path("FEM_Внешний_редактор.dxf")
rdwg.write_from_dxf(src, "Обмен.dwg")
data = rdwg.dwg_from_dxf(src.read_bytes())  # вариант без записи на диск
```

Используйте свежий текстовый DXF в UTF-8 из FEM. Поддержаны слои, точки, полилинии с дугами, вставки блоков колонн, исходные ID и паспорт проекта. Сначала преобразуйте экспорт FEM в DWG, затем вносите изменения в CAD. Для возврата в FEM требуется паспорт. У чертежа, созданного с нуля через `Writer`, такого паспорта нет. Произвольные DXF и файлы после повторного сохранения в CAD выходят за рамки этого конвертера.

## Чтение

```python
from pathlib import Path
import rconcretedwg as rdwg

doc = rdwg.read(Path("План.dwg"))
print(doc.version, doc.insunits, doc.millimeters_per_unit)

layers = doc.layers
for item in doc.modelspace():
    if item["kind"] == "LINE":
        print(layers[item["layer_handle"]]["name"], item["start"], item["end"])

for contour in doc.polyline_contours(layer="!Колонны", closed_only=True):
    print(contour["layer"], contour["vertices"], contour["segments"])
```

### Контуры полилиний в мировых координатах

`doc.polyline_contours(layer=None, *, closed_only=False)` возвращает видимые размещения `LWPOLYLINE` и поддерживаемых `POLYLINE` в пространстве модели. `layer` задаёт точное имя эффективного слоя. В выборке применяется общий лимит в миллион вершин. Координаты XYZ остаются в единицах DWG.

В каждой записи есть `closed`, список мировых вершин `vertices` и сегменты `segments` в порядке обхода. Для замкнутого контура последний сегмент соединяет последнюю и первую вершины. `insert_path` и `block_instance` помогают различать размещения одной исходной сущности `source_handle`.

- `LINE` содержит `start` и `end` в мировых XYZ.
- `ARC` и `ELLIPTIC_ARC` дополнительно содержат `center`, два мировых вектора `axis_u` и `axis_v` и знаковый `sweep` в радианах. У круговой дуги `radius` содержит мировой радиус, у эллиптической равен `None`. Векторы уже учитывают вложенные вставки, включая отражение и неравномерный масштаб. `axis_u` направлен от центра к началу дуги. [Аффинное преобразование окружности](https://cs.uef.fi/matematiikka/kurssit/MathematicsVisualizationMedia/CourseMaterial/MathematicsVisualizationMediaLehman2013.pdf#page=29)

Чтобы получить промежуточную точку дуги, подставьте долю её параметра `f` от 0 до 1.

```python
from math import cos, sin

def arc_point(segment, fraction):
    angle = fraction * segment["sweep"]
    return tuple(
        c + u * cos(angle) + v * sin(angle)
        for c, u, v in zip(segment["center"], segment["axis_u"], segment["axis_v"])
    )
```

### Подробный пример с размещениями блоков

[inspect_dwg.py](examples/inspect_dwg.py) печатает сводку по чертежу и координаты примитивов. Из папки с этим README можно запустить его на тестовом чертеже, подставив свой путь к DWG.

```powershell
python .\examples\inspect_dwg.py "C:\Чертежи\План.dwg"
python .\examples\inspect_dwg.py "C:\Чертежи\План.dwg" --layer '!Колонны' --limit 4
```

1. Скрипт читает версию, единицы чертежа и таблицы слоёв и блоков. Сводка по `doc.entities()` считает записи в файле, включая определения блоков и объекты на листах.
2. `doc.modelspace()` показывает видимые размещения. Несколько вставок одного контура могут иметь общий `source_handle`. Для каждой скрипт печатает путь вставок, эффективный цвет и мировые координаты.
3. Для линии мировые концы уже доступны в записи размещения. Для полилинии скрипт использует `polyline_contours()`. Он печатает мировые вершины, типы дуг и угол `sweep` относительно возвращаемых векторов.
4. `--layer` фильтрует по эффективному слою, `--limit` задаёт число показанных размещений. Без `--layer` выводится сводка по всем слоям.

- `read(path)` принимает строку или `os.PathLike`. Для файла в памяти используйте `read_bytes(data)` с объектом `bytes`.
- `doc.entities(kind=None)` возвращает исходные сущности, включая содержимое блоков и листов. Поддерживаемые фильтры — `LINE`, `ARC`, `CIRCLE`, `ELLIPSE`, `LWPOLYLINE`, `POLYLINE`, `TEXT`, `MTEXT`, `HATCH` и `INSERT`. `doc.layers` и `doc.blocks` индексируются целочисленными DWG handles.
- `doc.modelspace()` раскрывает видимые вставки в пространстве модели. Запись содержит `source_handle`, эффективные слой и цвет, путь вставок `insert_path` и аффинную матрицу `transform` (3 строки по 4 значения). У `LINE` также есть готовые мировые координаты `start` и `end`. Для остальных примитивов исходная геометрия доступна через `doc.entities()` по `handle`. Если сущность хранит точки в OCS, сначала используйте её нормаль `extrusion` для перехода в локальную WCS, затем применяйте матрицу вставки.
- Координаты остаются в единицах чертежа. Дуги и углы вставок используют радианы. Для полилиний сохраняются `bulge`, признак замкнутости и ширины, для штриховок — границы, параметры узора и градиент.
- `doc.skipped_object_types` и `doc.skipped_features` содержат счётчики пропусков парсера. Если исходная строка не декодируется, соответствующее поле имеет значение `None`, а ключи с суффиксами `_bytes` и `_code_page` сохраняют исходные данные.
- Ошибка чтения пути поднимает `OSError` или его подкласс. Ошибки разбора и раскрытия блоков поднимают `rdwg.DwgError`. Поддерживается подмножество геометрии DWG R2000, R2007, R2010, R2013 и R2018. Лимит входного файла — 64 МиБ. Ссылки XREF могут потребовать отдельной обработки.

## Сборка из исходников

Из корня репозитория при установленных Rust, системном линковщике и CPython 3.10+ выполните `python -m pip install ./python`. Можно установить пакет прямо из Git.

```sh
python -m pip install "git+https://github.com/NikitaTsybin/rconcrete-dwg.git@v0.3.1#subdirectory=python"
```

Чтобы собрать собственный wheel, выполните из папки `python` следующие команды.

```powershell
python -m pip install "maturin>=1.8,<2"
python -m maturin build --release --locked
```

Для других ОС и архитектур wheel собирается отдельно.
