"""Makes made-up sample files in the 財政部 platform export layout (no real data)."""
import sys, random, openpyxl
random.seed(7)
H1 = ['發票號碼','買受人註記','格式代號','發票狀態','發票日期','買方統一編號','買方名稱','賣方統一編號','賣方名稱','寄送日期','銷售額合計','應稅銷售額','零稅銷售額','免稅銷售額','營業稅','總計','課稅別','匯率\n','載具類別編號','載具號碼1','載具號碼2','總備註','開立確認時間','最後異動時間','MIG訊息類別','傳送方統編','傳送方名稱']
H2 = ['發票號碼','發票日期','序號','品名','數量','單位','單價','金額','單一欄位備註','相關號碼']
SUBJ, SUBJ_NAME = '99990004', '範例保全股份有限公司'
def wb_out(path, heads, details):
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = 'btb411w_xls1'
    ws.append(H1 + [None])
    for r in heads: ws.append([None if v is None else str(v) for v in r] + [None])
    ws2 = wb.create_sheet('btb411w_xls2'); ws2.append(H2)
    for r in details: ws2.append([None if v is None else str(v) for v in r])
    wb.save(path)
def head(no, mark, fmt, status, date, bid, bname, sid, sname, sales, tax, carrier=None):
    return [no, mark, fmt, status, date, bid, bname, sid, sname, date[:10], sales, sales, 0, 0, tax, sales+tax, '應稅', 0, carrier, None, None, None, date, date, 'F0401', '00000000', '範例加值中心']
def head_kind(no, date, bid, bname, sid, sname, taxable, zero, exempt, tax, kind, fmt='35'):
    """One invoice with its 課稅別 and the 應稅 / 零稅 / 免稅 parts."""
    sales = taxable + zero + exempt
    return [no, None, fmt, '開立已確認', date, bid, bname, sid, sname, date[:10], sales, taxable, zero, exempt, tax, sales + tax, kind, 0, None, None, None, None, date, date, 'F0401', '00000000', '範例加值中心']
MIX = '混合應稅與免稅或零稅率'
out = sys.argv[1]
# 銷項
heads, det = [], []
buyers = [('99990009','範例社區管理委員會'),('99990010','範例建設股份有限公司'),('0000000000','某某大廈管理委員會'),('0000000000','某某社區管理委員會'),('99990015','範例資訊股份有限公司')]
n = 100000
for i in range(40):
    n += 1 if i not in (12, 25) else 2
    bid, bname = random.choice(buyers)
    amt = random.choice([9524, 52000, 120000, 146667, 172500])
    status = '作廢已確認' if i == 30 else '開立已確認'
    date = f'2026-{11 if i < 22 else 12}-{(i % 20) + 3:02d} 10:{i:02d}:00'
    if bid.startswith('0000'):
        heads.append(head(f'XY{n:08d}', None, '35', status, date, bid, bname, SUBJ, SUBJ_NAME, amt, 0))
        det.append([f'XY{n:08d}', date, '1', '保全服務費', 1, None, amt, amt, '115.11', None])
    else:
        tax = round(amt * 0.05)
        heads.append(head(f'XY{n:08d}', None, '35', status, date, bid, bname, SUBJ, SUBJ_NAME, amt, tax))
        det.append([f'XY{n:08d}', date, '1', '保全服務費', 1, None, amt, amt, '115.11', None])
# 課稅別: 免稅、零稅率、混合, a blank buyer 統編 and a B2C 混合 invoice
for no, date, bid, bname, tx, zero, ex, tax, kind, lines in [
    ('XY00100043', '2026-12-23 11:00:00', '99990009', '範例社區管理委員會', 0, 0, 30000, 0, '免稅', [('代收代付管理費', 30000)]),
    ('XY00100044', '2026-12-23 11:00:00', '99990015', '範例資訊股份有限公司', 0, 50000, 0, 0, '零稅率', [('境外系統維護服務', 50000)]),
    ('XY00100045', '2026-12-24 11:00:00', '99990010', '範例建設股份有限公司', 20000, 0, 5000, 1000, MIX, [('保全服務費', 20000), ('代收代付清潔費', 5000)]),
    ('XY00100046', '2026-12-24 11:00:00', '', '範例個人', 10500, 0, 0, 0, '應稅', [('保全服務費', 10500)]),
    ('XY00100047', '2026-12-25 11:00:00', '0000000000', '某某社區管理委員會', 10500, 0, 2000, 0, MIX, [('保全服務費', 10500), ('代收代付管理費', 2000)]),
]:
    heads.append(head_kind(no, date, bid, bname, SUBJ, SUBJ_NAME, tx, zero, ex, tax, kind))
    for j, (nm, amt) in enumerate(lines, 1):
        det.append([no, date, j, nm, 1, None, amt, amt, None, None])
wb_out(f'{out}/{SUBJ}_銷項_20261221000000.xlsx', heads, det)
# 進項
heads, det = [], []
items = [
    ('範例文具行', '99990009', [('A4 影印紙', 1, 500), ('原子筆', 10, 15)]),
    ('範例咖啡館', '99990010', [('拿鐵咖啡', 3, 120)]),
    ('範例百貨股份有限公司', '99990015', [('商品', 1, 3200)]),
    ('範例加油站', '99990021', [('九五無鉛汽油', 30, 31.2)]),
    ('範例電信股份有限公司', '99990026', [('行動電話費', 1, 1399)]),
    ('範例停車場', '99990031', [('停車費', 1, 60)]),
    ('範例清潔有限公司', '99990036', [('辦公室清潔服務費', 1, 18000), ('清潔劑', 2, 250)]),
    ('範例量販店', '99990042', [('衛生紙', 2, 299), ('洋芋片', 3, 45)]),
    ('範例電腦股份有限公司', '99990047', [('伺服器主機', 1, 168000)]),
    ('範例旅館', '99990052', [('住宿', 1, 2800)]),
]
k = 500000
for i in range(30):
    sname, sid, lines = items[i % len(items)]
    k += 1
    date = f'2026-12-{(i % 18) + 1:02d} 09:{i:02d}:00'
    total = round(sum(q * p for _, q, p in lines))
    sales = round(total / 1.05); tax = total - sales
    mark = '得抵扣之進貨及費用' if i % 7 == 0 else None
    heads.append(head(f'ZZ{k:08d}', mark, '25', '開立已確認', date, SUBJ, SUBJ_NAME, sid, sname, sales, tax))
    for j, (nm, q, p) in enumerate(lines, 1):
        det.append([f'ZZ{k:08d}', date, j, nm, q, None, p, round(q * p), None, None])
# 課稅別: 免稅、混合、零稅率
for no, date, sid, sname, tx, zero, ex, tax, kind, lines in [
    ('ZZ00500031', '2026-12-13 11:00:00', '99990057', '範例農產行', 0, 0, 1200, 0, '免稅', [('蔬菜', 1200)]),
    ('ZZ00500032', '2026-12-14 11:00:00', '99990063', '範例文具郵務行', 1000, 0, 300, 50, MIX, [('影印紙', 1050), ('郵資', 300)]),
    ('ZZ00500033', '2026-12-15 11:00:00', '99990068', '範例國際物流股份有限公司', 0, 8000, 0, 0, '零稅率', [('國際運費', 8000)]),
]:
    heads.append(head_kind(no, date, SUBJ, SUBJ_NAME, sid, sname, tx, zero, ex, tax, kind, '25'))
    for j, (nm, amt) in enumerate(lines, 1):
        det.append([no, date, j, nm, 1, None, amt, amt, None, None])
wb_out(f'{out}/{SUBJ}_進項_20261221000000.xlsx', heads, det)
print('ok')
# 範例統編資料庫 CSV (假資料，格式同全國營業(稅籍)登記資料集)
rows = [('營業地址','統一編號','總機構統一編號','營業人名稱','資本額','設立日期','組織別名稱','使用統一發票','行業代號','名稱','行業代號1','名稱1','行業代號2','名稱2','行業代號3','名稱3')]
inds = {'範例文具行': ('464211','文具批發'), '範例咖啡館': ('563111','咖啡館'), '範例百貨股份有限公司': ('471111','百貨公司'),
        '範例加油站': ('473111','加油站'), '範例電信股份有限公司': ('610111','有線電信業'), '範例停車場': ('522111','停車場'),
        '範例清潔有限公司': ('812111','清潔服務'), '範例量販店': ('471912','量販店'), '範例電腦股份有限公司': ('465211','電腦及其週邊設備批發'),
        '範例旅館': ('551011','旅館')}
for sname, sid, _ in items:
    code, label = inds[sname]
    rows.append(('範例市範例路1號', sid, '', sname, '1000000', '1000101', '有限公司', 'Y', code, label, '', '', '', '', '', ''))
rows.append(('範例市範例路2號', SUBJ, '', SUBJ_NAME, '5000000', '1000101', '股份有限公司', 'Y', '800111', '保全服務', '', '', '', '', '', ''))
import csv
with open(f'{out}/範例統編資料庫.csv', 'w', encoding='utf-8-sig', newline='') as f:
    csv.writer(f).writerows(rows)
