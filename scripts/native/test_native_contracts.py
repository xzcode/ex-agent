"""Focused regressions for preserving the legal bytes of shipped native dependencies."""
from __future__ import annotations
import hashlib,importlib.util,io,json,tempfile,unittest,uuid,zipfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location("mobile_package",ROOT/"scripts/mobile/mobile-package.py")
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
export_spec=importlib.util.spec_from_file_location("installed_smoke",ROOT/"scripts/native/installed_smoke.py")
exports=importlib.util.module_from_spec(export_spec);export_spec.loader.exec_module(exports)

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
