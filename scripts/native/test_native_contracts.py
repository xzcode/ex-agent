"""Focused regressions for native evidence and the legal bytes of shipped dependencies."""
from __future__ import annotations
import hashlib,importlib.util,io,json,tempfile,unittest,uuid,zipfile
from pathlib import Path
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location("mobile_package",ROOT/"scripts/mobile/mobile-package.py")
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
export_spec=importlib.util.spec_from_file_location("installed_smoke",ROOT/"scripts/native/installed_smoke.py")
exports=importlib.util.module_from_spec(export_spec);export_spec.loader.exec_module(exports)

android_spec=importlib.util.spec_from_file_location("android_native_auth_smoke",ROOT/"scripts/mobile/mobile-android-auth-smoke.py")
android=importlib.util.module_from_spec(android_spec);android_spec.loader.exec_module(android)

class AndroidHierarchyEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory();self.root=Path(self.temp.name)
        self.path=self.root/"observation.xml"
    def tearDown(self):self.temp.cleanup()
    def observe(self,outcomes):
        self.dumps=[];self.reads=[];self.removed=[];self.waits=[]
        successful=set()
        payloads={}
        def device(command,**_):
            if command[:5]==["adb","shell","uiautomator","dump","--windows"]:
                remote=command[-1]
                self.assertRegex(remote,r"^/sdcard/ex-agent-auth-smoke-[0-9a-f]{32}\.xml$")
                self.assertNotIn(remote,self.dumps)
                self.dumps.append(remote)
                outcome=outcomes[len(self.dumps)-1]
                if outcome=="timeout":raise android.subprocess.TimeoutExpired(command,60)
                completed="UI hierchary dumped to: "+remote+"\n"
                payloads[remote]='<hierarchy observation="failed-attempt"/>'
                if outcome=="busy":return android.subprocess.CompletedProcess(command,3,completed,"")
                if outcome=="stderr":return android.subprocess.CompletedProcess(command,1,completed,"transport disconnected")
                if outcome=="error":return android.subprocess.CompletedProcess(command,1,"ERROR: no UI root","")
                successful.add(remote)
                payloads[remote]="<invalid" if outcome=="invalid" else '<hierarchy observation="fresh"/>'
                return android.subprocess.CompletedProcess(command,0,completed,"")
            if command[:3]==["adb","shell","cat"]:
                remote=command[-1];self.reads.append(remote)
                self.assertIn(remote,successful,"A nonzero dump must never supply accepted XML")
                return android.subprocess.CompletedProcess(command,0,payloads[remote],"")
            if command[:4]==["adb","shell","rm","-f"]:
                remote=command[-1];self.assertIn(remote,self.dumps);self.removed.append(remote)
                return android.subprocess.CompletedProcess(command,0,"","")
            self.fail("Observation retry issued an unexpected device command: "+str(command))
        with patch.object(android.subprocess,"run",side_effect=device),patch.object(android.time,"sleep") as sleep:
            try:return android.hierarchy(self.path)
            finally:self.waits=[call.args for call in sleep.call_args_list]
    def test_reported_completion_with_nonzero_status_requires_new_successful_xml(self):
        tree=self.observe(["busy","ok"])
        self.assertEqual(tree.get("observation"),"fresh")
        self.assertEqual(len(self.dumps),2)
        self.assertEqual(self.reads,[self.dumps[-1]])
        self.assertEqual(self.removed,self.dumps)
        self.assertEqual(self.waits,[(1,)])
        self.assertIn('observation="fresh"',self.path.read_text(encoding="utf-8"))
        records=[json.loads(line) for line in (self.root/"auth-dump-retries.jsonl").read_text(encoding="utf-8").splitlines()]
        self.assertEqual(len(records),1);self.assertEqual(records[0]["exit_code"],3)
        self.assertTrue(records[0]["retry"])
    def test_other_errors_and_timeouts_are_not_retried(self):
        for outcome in ("stderr","error","timeout"):
            with self.subTest(outcome=outcome),self.assertRaises(RuntimeError):self.observe([outcome])
            self.assertEqual(len(self.dumps),1);self.assertEqual(self.reads,[])
            self.assertEqual(self.removed,self.dumps);self.assertEqual(self.waits,[])
            self.assertFalse(self.path.exists())
    def test_three_nonzero_completions_cannot_reuse_previous_evidence(self):
        self.path.write_text("previous local evidence",encoding="utf-8")
        with self.assertRaisesRegex(RuntimeError,"three completion-status attempts"):
            self.observe(["busy"]*3)
        self.assertEqual(len(self.dumps),3);self.assertEqual(self.reads,[])
        self.assertEqual(self.removed,self.dumps);self.assertEqual(self.waits,[(1,),(1,)])
        self.assertEqual(self.path.read_text(encoding="utf-8"),"previous local evidence")
        records=[json.loads(line) for line in (self.root/"auth-dump-retries.jsonl").read_text(encoding="utf-8").splitlines()]
        self.assertEqual(len(records),3);self.assertFalse(records[-1]["retry"])
    def test_successful_status_still_requires_parseable_fresh_xml(self):
        with self.assertRaises(android.ET.ParseError):self.observe(["invalid"])
        self.assertEqual(len(self.dumps),1);self.assertEqual(self.waits,[])
        self.assertEqual(self.removed,self.dumps);self.assertFalse(self.path.exists())

class NativeExportEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory();self.root=Path(self.temp.name)
        self.output=self.root/"evidence";self.output.mkdir()
        self.path=self.root/f"ex-agent-conversation-{uuid.uuid4()}.md"
        self.data="# New conversation\n\n## You\n/chain\n\n## EX Agent\n结果：600\n".encode("utf-8")
        self.path.write_bytes(self.data)
        self.report={"status":"saved","path":str(self.path),"bytes":len(self.data),
                     "sha256":hashlib.sha256(self.data).hexdigest(),"content_verified":True}
    def tearDown(self):self.temp.cleanup()
    def test_completed_export_is_preserved_byte_for_byte(self):
        record=exports.preserve_export(self.report,self.output)
        self.assertEqual(record["file"],"conversation.md")
        self.assertEqual((self.output/record["file"]).read_bytes(),self.data)
    def test_claimed_success_cannot_replace_real_bytes_or_contents(self):
        for change in [{"status":"requested"},{"content_verified":False},{"bytes":1},{"sha256":"0"*64}]:
            with self.subTest(change=change),self.assertRaises(ValueError):
                exports.preserve_export({**self.report,**change},self.output)
        self.path.write_text("# Empty conversation\n",encoding="utf-8")
        self.report.update(bytes=self.path.stat().st_size,sha256=hashlib.sha256(self.path.read_bytes()).hexdigest())
        with self.assertRaisesRegex(ValueError,"actual smoke conversation"):
            exports.preserve_export(self.report,self.output)
    def test_missing_relative_or_page_named_destination_is_rejected(self):
        for path in [self.path.name,str(self.root/"page-supplied.md"),str(self.root/f"ex-agent-conversation-{uuid.uuid4()}.md")]:
            with self.subTest(path=path),self.assertRaises(ValueError):
                exports.preserve_export({**self.report,"path":path},self.output)

class RuntimeNoticeTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory();self.root=Path(self.temp.name);self.output=self.root/"output";self.output.mkdir()
    def tearDown(self):self.temp.cleanup()
    def inventory(self,files):
        path=self.root/"inventory.json";path.write_text(json.dumps([str(p) for p in files]), encoding="utf-8");return path
    def activity(self,name="activity.aar",license_bytes=b"Original copyright\nApache License\n"):
        path=self.root/name;path.parent.mkdir(parents=True,exist_ok=True)
        jar=io.BytesIO()
        with zipfile.ZipFile(jar,"w") as content:
            content.writestr("META-INF/androidx/activity/activity/LICENSE.txt",license_bytes)
            content.writestr("META-INF/NOTICE.txt",b"Unmodified nested notice\n")
        with zipfile.ZipFile(path,"w") as archive:archive.writestr("classes.jar",jar.getvalue())
        return path
    def test_nested_original_license_and_notice_are_preserved_with_hashes(self):
        payload="Copyright 原作者\n".encode()+b"\xff"
        result=module.copy_runtime_notices(self.inventory([self.activity(license_bytes=payload)]),self.output)
        self.assertEqual(result["runtimeArchives"],1);self.assertEqual(result["embeddedLegalFiles"],2)
        manifest=json.loads((self.output/result["file"]).read_text( encoding="utf-8"))
        records=manifest["artifacts"][0]["embeddedLegalFiles"]
        preserved=[(self.output/r["file"]).read_bytes() for r in records]
        self.assertIn(payload,preserved)
        for record in records:
            data=(self.output/record["file"]).read_bytes()
            self.assertEqual(record["bytes"],len(data));self.assertEqual(record["sha256"],hashlib.sha256(data).hexdigest())
            self.assertTrue(record["archiveEntry"].startswith("classes.jar!/"))
    def test_equal_archive_names_with_different_bytes_keep_separate_provenance(self):
        first=self.activity("one/activity.aar",b"First original license\n")
        second=self.activity("two/activity.aar",b"Second original license\n")
        result=module.copy_runtime_notices(self.inventory([first,second]),self.output)
        self.assertEqual(result["runtimeArchives"],2)
        data=json.loads((self.output/result["file"]).read_text( encoding="utf-8"))
        first_path=data["artifacts"][0]["embeddedLegalFiles"][0]["file"]
        second_path=data["artifacts"][1]["embeddedLegalFiles"][0]["file"]
        self.assertNotEqual(first_path,second_path)
    def test_missing_actual_activity_license_blocks_distribution(self):
        path=self.root/"empty.aar"
        with zipfile.ZipFile(path,"w") as archive:archive.writestr("NOTICE",b"Notice only")
        with self.assertRaisesRegex(ValueError,"Activity license"):module.copy_runtime_notices(self.inventory([path]),self.output)
    def test_empty_or_unexpected_runtime_inventory_is_rejected(self):
        with self.assertRaises(ValueError):module.copy_runtime_notices(self.inventory([]),self.output)
        text=self.root/"runtime.txt";text.write_text("not a runtime archive", encoding="utf-8")
        with self.assertRaisesRegex(ValueError,"Unexpected runtime"):module.copy_runtime_notices(self.inventory([text]),self.output)
if __name__=="__main__":unittest.main()
