"""Writes a small valid STDF file and damaged copies of it, and some ATDF files, into the directory given as argument."""
import os, struct, sys
os.makedirs(sys.argv[1], exist_ok=True)
os.chdir(sys.argv[1])
def C(s): b=s.encode(); return bytes([len(b)])+b
def rec(t,s,body): return struct.pack('<HBB',len(body),t,s)+body
def U1(x): return bytes([x])
def U2(x): return struct.pack('<H',x)
def U4(x): return struct.pack('<I',x)
def I2(x): return struct.pack('<h',x)
def R4(x): return struct.pack('<f',x)
FAR=rec(0,10,U1(2)+U1(4))
MIR=rec(1,10,U4(1700000000)+U4(1700000100)+U1(1)+b'P'+b' '+U2(0)*0+U2(65535)+b' '+b'\x20'*0+b'')  # replaced below
MIR=rec(1,10,U4(1700000000)+U4(1700000100)+U1(1)+b'P'+b' '+U2(65535)+b'\x20'+b'\x20'+b'\x20'+C('LOT1')+C('CHIP')+C('node')+C('TST')+C('prog')+C('1')+C('exec')+C('1')+C('op'))
# MIR layout: SETUP_T START_T STAT_NUM MODE_COD RTST_COD PROT_COD BURN_TIM CMOD_COD LOT_ID PART_TYP NODE_NAM TSTR_TYP JOB_NAM
MIR=rec(1,10,U4(1700000000)+U4(1700000100)+U1(1)+b'P'+b' '+b' '+U2(65535)+b' '+C('LOT1')+C('CHIP')+C('node')+C('TST')+C('prog'))
WIR=rec(2,10,U1(1)+U1(255)+U4(1700000100)+C('W01'))
def PIR(s): return rec(5,10,U1(1)+U1(s))
def PTR(s,r): return rec(15,10,U4(1001)+U1(1)+U1(s)+U1(0)+U1(0)+R4(r)+C('leak'))
def PRR(s,x,y,hb,sb,fl=0): return rec(5,20,U1(1)+U1(s)+U1(fl)+U2(1)+U2(hb)+U2(sb)+I2(x)+I2(y)+U4(10)+C('')+C('')+C(''))
WRR=rec(2,20,U1(1)+U1(255)+U4(1700000200)+U4(2)+U4(0)+U4(0)+U4(2)+U4(0xffffffff)+C('W01'))
PCR=rec(1,30,U1(1)+U1(255)+U4(2)+U4(0)+U4(0)+U4(2)+U4(0xffffffff))
HBR=rec(1,40,U1(255)+U1(255)+U2(1)+U4(2)+b'P')
SBR=rec(1,50,U1(255)+U1(255)+U2(1)+U4(2)+b'P')
MRR=rec(1,20,U4(1700000300))
parts=[PIR(1),PTR(1,1.5),PRR(1,3,4,1,1),PIR(2),PTR(2,2.5),PRR(2,4,4,1,1)]
good=[FAR,MIR,WIR]+parts+[WRR,PCR,HBR,SBR,MRR]
names=['FAR','MIR','WIR','PIR1','PTR1','PRR1','PIR2','PTR2','PRR2','WRR','PCR','HBR','SBR','MRR']
def w(n,recs): open(n,'wb').write(b''.join(recs))
w('valid.stdf',good)
for i,n in enumerate(names):
    if n in('PTR1','PTR2','HBR','SBR','WIR','WRR'): pass
    w(f'drop_{n}.stdf',good[:i]+good[i+1:])
d=b''.join(good)
w('trunc_in_PRR.stdf',[d[:len(b''.join(good[:8]))-5]])
# invalid values
bad=list(good)
bad[1]=rec(1,10,MIR[4:4+9]+b'X'+MIR[14:])  # invalid MODE_COD
w('bad_MODE_COD.stdf',bad)
bad=list(good); bad[0]=rec(0,10,U1(9)+U1(4)); w('bad_FAR_cpu.stdf',bad)
bad=list(good); bad[0]=rec(0,10,U1(2)+U1(3)); w('bad_FAR_ver.stdf',bad)
bad=list(good); bad[1]=rec(1,10,MIR[4:4+14]); w('short_MIR.stdf',bad)
bad=list(good); bad[5]=PRR(1,3,4,70000 if False else 40000,1); w('bad_bin.stdf',bad)
bad=list(good); bad[4]=rec(15,10,U4(1001)+U1(1)+U1(1)+U1(0)+U1(0)+struct.pack('<I',0x7fc00000)+C('leak')); w('nan_result.stdf',bad)
bad=list(good); bad[2]=rec(2,10,U1(1)); w('short_WIR.stdf',bad)
bad=list(good); bad[3]=rec(5,10,U1(1)); w('short_PIR.stdf',bad)
w('two_MIR.stdf',good[:2]+[MIR]+good[2:])
w('garbage_mid.stdf',good[:5]+[b'\x13\x37\xff\xfe\x00\x01\x02']+good[5:])

VALID_ATDF = """FAR:A|4|2|S
MIR:LOT1|CHIP|prog|node|TST|8:00:00 1-JAN-2020|8:05:00 1-JAN-2020|op|P|1
SDR:1|1|1,2
WIR:1|8:05:00 1-JAN-2020|1|W01
PIR:1|1
PTR:1001|1|1|1.5|P||leak|||nA|0|5
PRR:1|1|1|1|P|1|1|3|4
PIR:1|2
PTR:1001|1|2|9.5|F||leak||H|nA|0|5
PRR:1|2|2|1|F|2|2|4|4
WRR:1|8:09:00 1-JAN-2020|2|W01|1
PCR:||2|0|0|1
HBR:||1|1|P
HBR:||2|1|F
SBR:||1|1|P
SBR:||2|1|F
MRR:8:10:00 1-JAN-2020
"""
def wt(n, t): open(n, 'w', newline='').write(t)
wt('valid.atdf', VALID_ATDF)
wt('atdf_cut_short.atdf', VALID_ATDF[:330])
wt('atdf_no_MIR.atdf', VALID_ATDF.replace(VALID_ATDF.splitlines()[1] + "\n", ""))
wt('atdf_bad_time.atdf', VALID_ATDF.replace("8:00:00 1-JAN-2020", "8:00:00 1-FOO-2020", 1))
wt('atdf_bad_number.atdf', VALID_ATDF.replace("|1|1|1.5|P|", "|1|1|abc|P|", 1))
wt('atdf_bad_pass_fail.atdf', VALID_ATDF.replace("PRR:1|1|1|1|P|", "PRR:1|1|1|1|Q|", 1))
wt('atdf_crlf_and_continuation.atdf', VALID_ATDF.replace("leak|||nA|0|5", "leak|||\n nA|0|5", 1).replace("\n", "\r\n"))
wt('atdf_other_separator.atdf', VALID_ATDF.replace("|", "^"))

w('two_files_in_one.stdf', [b''.join(good), b''.join(good[:1] + good[1:2] + good[2:-1]), b''.join(good)])
wt('two_files_in_one.atdf', VALID_ATDF + VALID_ATDF.replace("LOT1", "LOT2"))
