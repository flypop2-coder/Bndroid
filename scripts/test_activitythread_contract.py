import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("activity_contract", Path(__file__).with_name("extract-activitythread-contract.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class ContractTests(unittest.TestCase):
    def test_codes_must_come_from_matching_classes_and_method_shapes(self):
        source = []
        for number, (owner, field) in enumerate(module.WANTED, 1):
            source += [f"Class #0\nClass descriptor : '{owner}'\n", f"name : '{field}'\n", f"value : {number}\n"]
        for (owner, name), signature in module.SIGNATURES.items():
            source += [f"Class #0\nClass descriptor : '{owner}'\n", f"name : '{name}'\n", f"type : '{signature}'\n"]
        self.assertEqual(module.extract(source), dict(zip(module.WANTED.values(), range(1, len(module.WANTED) + 1))))
        for bad in (source + source, source[:-1], [s.replace("value : 1", "value : 0") for s in source],
                    [s.replace("moveActivityTaskToBack", "moveTaskToBack") for s in source],
                    [s.replace("getUriPermissions", "getLegacyUriPermissions") for s in source],
                    [s.replace("Landroid/net/Network;", "Landroid/net/NetworkInfo;") for s in source],
                    [s.replace("Landroid/app/IApplicationThread;J", "Landroid/app/IApplicationThread;I") for s in source]):
            with self.assertRaises(ValueError):
                module.extract(bad)
